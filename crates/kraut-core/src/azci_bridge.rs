//! Direct library bridge to `azlin-azci` (`azci` crate, built with `default-features = false,
//! features = ["mesh"]` — no `gui`, no `metrics-db`, no BUSL-1.1 `singlepass`).
//!
//! Provides:
//! - [`dispatch_cli`] for a hidden `__azci` subcommand in `kraut-cli` (runs the real `azci`
//!   protocol inside a captured child process with zero ratatui alt-screen corruption).
//! - [`detect_azci_network`] reading the machine's live `azci` mesh membership quietly.
//! - [`open_door_proxy_if_needed`] wrapping `azci::door::Door` with `Setup::allow_write` wired
//!   to `SandboxPolicy::network_write` and denied hosts recorded into `DetectedNeedsQueue`.
//! - [`run_local_sandboxed_streaming`] using `azci::runner::wasmer_line` + `azci::engine::WasmerChild`
//!   when Wasmer + `wasmer/bash` are available, falling back cleanly to
//!   `crate::sandbox::build_sandboxed_std_shell_with_policy` otherwise.
//! - [`run_azci_via_self_streaming`] spawning `current_exe() __azci ...` and streaming output.

use crate::sandbox::{
    AccessNeed, AccessNeedKind, NetworkAccess, OverlayPaths, SandboxMode, SandboxPolicy,
    build_sandboxed_std_shell_with_policy, detect_backend, overlay_modified_files, prepare_overlay,
    prescan_shell_command, record_access_need, scan_stderr_for_denials, secret_paths_to_hide,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// Parsed `/run` target classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunTarget {
    Usage,
    Ci { event: String, raw: String },
    LocalSandbox { cmd: String },
}

/// Loopback proxy address and environment variables returned by [`ensure_door_for_policy`].
pub type DoorEndpoint = (SocketAddr, Vec<(String, String)>);

/// Actionable failure class detected from `azci` / build / sandbox output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AzciActionKind {
    PaymentRequired,
    NoRunners,
    VaultRequired,
}

/// Structured prompt surfaced when an `azci` or sandboxed command fails for a recoverable reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzciActionPrompt {
    pub kind: AzciActionKind,
    pub message: String,
    pub url: Option<String>,
    pub options: Vec<String>,
}

/// Detected `azci` mesh network state for `/run ci`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AzciNetworkChoice {
    Configured(String),
    NeedsChoice(Vec<String>),
}

/// Execution engine selected for a `/run` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEngine {
    Wasix,
    OsSandbox(String),
    Azci { args: Vec<String> },
}

/// Summary returned after a streaming `/run` or `__azci` execution finishes.
#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub exit_code: i32,
    pub engine: RunEngine,
    pub overlay_modified: Vec<PathBuf>,
    pub overlay_root: Option<PathBuf>,
    pub overlay: Option<OverlayPaths>,
    pub detected_needs: Vec<AccessNeed>,
    pub notice: Option<String>,
}

/// Delegate CLI arguments directly to the compiled-in `azci` library (`azci::command`).
///
/// Intended for a hidden `kraut __azci <args...>` subcommand so the TUI can capture `azci`
/// stdout/stderr over pipes without corrupting the alternate screen or requiring a separate binary.
pub fn dispatch_cli(args: &[String]) -> Result<u8, String> {
    azci::command(args)
}

/// Classify `/run` arguments into usage help, an `azci` CI workflow dispatch, or a local sandboxed command.
pub fn classify_run_target(args: &str) -> RunTarget {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return RunTarget::Usage;
    }
    if trimmed == "ci" {
        return RunTarget::Ci {
            event: "ci:push".into(),
            raw: "ci".into(),
        };
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    if first.starts_with("ci:") || first.ends_with(".yml") || first.ends_with(".yaml") {
        return RunTarget::Ci {
            event: first.to_string(),
            raw: trimmed.to_string(),
        };
    }
    RunTarget::LocalSandbox {
        cmd: trimmed.to_string(),
    }
}

/// Discover workflow files under `<cwd>/.github/workflows/*.{yml,yaml}` (sorted filenames).
pub fn discover_ci_workflows(cwd: &Path) -> Vec<String> {
    let dir = cwd.join(".github").join("workflows");
    let Ok(read_dir) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut workflows: Vec<String> = read_dir
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let ext = path.extension()?.to_str()?.to_ascii_lowercase();
            if ext == "yml" || ext == "yaml" {
                Some(entry.file_name().to_string_lossy().into_owned())
            } else {
                None
            }
        })
        .collect();
    workflows.sort();
    workflows
}

/// Detect the active `azci` mesh network without triggering Keychain dialogs or SSH calls.
///
/// Order: `policy.azci_network` -> `<cwd>/azci.json` (`"network"`) ->
/// `azci::mesh::net::network::current(&Home::open_quietly())`.
pub fn detect_azci_network(cwd: &Path, policy: &SandboxPolicy) -> AzciNetworkChoice {
    if let Some(ref net) = policy.azci_network {
        let trimmed = net.trim();
        if !trimmed.is_empty() {
            return AzciNetworkChoice::Configured(trimmed.to_string());
        }
    }

    let azci_json_path = cwd.join("azci.json");
    if let Ok(text) = std::fs::read_to_string(&azci_json_path)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(net) = val.get("network").and_then(|v| v.as_str())
    {
        let trimmed = net.trim();
        if !trimmed.is_empty() {
            return AzciNetworkChoice::Configured(trimmed.to_string());
        }
    }

    let mut choices = vec!["local (here)".to_string()];
    if let Ok(home) = azci::mesh::net::util::Home::open_quietly()
        && let Ok(Some(cur)) = azci::mesh::net::network::current(&home)
    {
        let name = cur.name().trim().to_string();
        if !name.is_empty() && !choices.contains(&name) {
            choices.push(name);
        }
    }

    AzciNetworkChoice::NeedsChoice(choices)
}

/// Discover configured `azci` secrets store names quietly by reading `<node_dir>/stores.json`
/// without triggering OS Keychain prompts.
pub fn discover_secrets_stores() -> Vec<String> {
    const MAX_STORES_JSON_BYTES: u64 = 256 * 1024;
    let node_dir = azci::nodehome::node_dir()
        .ok()
        .or_else(|| dirs::home_dir().map(|h| h.join(".azlin").join("ci")));
    let Some(dir) = node_dir else {
        return Vec::new();
    };
    let path = dir.join("stores.json");
    let Ok(meta) = std::fs::metadata(&path) else {
        return Vec::new();
    };
    if !meta.is_file() || meta.len() > MAX_STORES_JSON_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(entries) = json.get("stores").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };

    let mut names = Vec::new();
    for entry in entries {
        if let Some(name) = entry.get("name").and_then(serde_json::Value::as_str) {
            let trimmed = name.trim();
            if !trimmed.is_empty() && !names.iter().any(|existing| existing == trimmed) {
                names.push(trimmed.to_string());
            }
        }
    }
    if let Some(active) = json.get("active").and_then(serde_json::Value::as_str) {
        let trimmed = active.trim();
        if let Some(pos) = names.iter().position(|n| n == trimmed) {
            let active_name = names.remove(pos);
            names.insert(0, active_name);
        }
    }
    names
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack.get(start..).and_then(|s| s.find(needle)) {
        let idx = start + rel;
        let end = idx + needle.len();
        let before_ok = idx == 0
            || bytes
                .get(idx.saturating_sub(1))
                .is_none_or(|b| !b.is_ascii_alphanumeric());
        let after_ok = bytes.get(end).is_none_or(|b| !b.is_ascii_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        start = end;
    }
    false
}

fn extract_first_https_url(text: &str) -> Option<String> {
    let idx = text.find("https://")?;
    let rest = &text[idx..];
    let raw: String = rest
        .chars()
        .take_while(|c| {
            !c.is_whitespace() && !matches!(c, ')' | ']' | '>' | '"' | '\'' | ',' | ';' | '`')
        })
        .collect();
    let cleaned = raw.trim_end_matches('.');
    let after_scheme = cleaned.strip_prefix("https://")?;
    if after_scheme.is_empty() {
        return None;
    }
    Some(cleaned.to_string())
}

/// Classify actionable `azci` / build / sandbox errors into a structured recovery prompt.
pub fn classify_azci_error(output: &str, policy: &SandboxPolicy) -> Option<AzciActionPrompt> {
    if output.trim().is_empty() {
        return None;
    }
    let lower = output.to_ascii_lowercase();

    let is_payment = lower.contains("insufficient credits")
        || lower.contains("no payment")
        || lower.contains("billing")
        || lower.contains("top up")
        || lower.contains("quota exceeded")
        || lower.contains("payment required")
        || contains_word(&lower, "402");
    if is_payment {
        let url =
            extract_first_https_url(output).or_else(|| Some("https://azlin.io/billing".into()));
        return Some(AzciActionPrompt {
            kind: AzciActionKind::PaymentRequired,
            message: "Payment or billing credits are required to continue this azci run.".into(),
            url,
            options: vec![
                "Open billing / top-up page".into(),
                "Configure crypto / x402 budget (/search)".into(),
                "Cancel".into(),
            ],
        });
    }

    let is_no_runners = lower.contains("no runner")
        || lower.contains("in no network")
        || lower.contains("no online member")
        || lower.contains("no answer")
        || lower.contains("not answered")
        || lower.contains("runner offline");
    if is_no_runners {
        return Some(AzciActionPrompt {
            kind: AzciActionKind::NoRunners,
            message: "No online azci runner answered for this job.".into(),
            url: None,
            options: vec![
                "Run locally in sandbox".into(),
                "Switch azci network".into(),
                "Cancel".into(),
            ],
        });
    }

    let mentions_secret_context =
        lower.contains("secret") || lower.contains("store") || lower.contains("vault");
    let is_vault = lower.contains("secret store")
        || lower.contains("secrets store")
        || lower.contains("no secrets")
        || lower.contains("keyring")
        || lower.contains("vault")
        || ((lower.contains("unauthenticated") || contains_word(&lower, "401"))
            && (policy.secrets_store.is_none() || mentions_secret_context));
    if is_vault {
        return Some(AzciActionPrompt {
            kind: AzciActionKind::VaultRequired,
            message: "A secrets store or vault authentication is required for this run.".into(),
            url: None,
            options: vec![
                "Connect secrets store (/sandbox)".into(),
                "Retry without secrets".into(),
                "Cancel".into(),
            ],
        });
    }

    None
}

/// Locate a `wasmer` binary on `PATH` or in standard `~/.azci/bin` / `~/.wasmer/bin` locations.
pub fn detect_wasmer_bin() -> Option<PathBuf> {
    if let Some(p) = crate::sandbox::find_in_path("wasmer") {
        return Some(p);
    }
    let home = dirs::home_dir()?;
    let bin_name = if cfg!(windows) {
        "wasmer.exe"
    } else {
        "wasmer"
    };
    for rel in [
        Path::new(".azci").join("bin").join(bin_name),
        Path::new(".wasmer").join("bin").join(bin_name),
    ] {
        let full = home.join(rel);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

/// Check whether a cached `wasmer/bash` webc exists locally so offline WASIX execution won't stall.
pub fn has_cached_wasmer_bash() -> bool {
    let mut roots = Vec::new();
    if let Ok(dir) = std::env::var("WASMER_CACHE_DIR")
        && !dir.trim().is_empty()
    {
        roots.push(PathBuf::from(dir));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".wasmer").join("cache"));
        roots.push(home.join(".azci").join("cache"));
        roots.push(home.join(".azci").join("tools"));
    }
    roots.iter().any(|r| r.is_dir() && dir_mentions_bash(r, 0))
}

fn dir_mentions_bash(dir: &Path, depth: usize) -> bool {
    if depth > 4 {
        return false;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if (name.contains("bash") && (name.ends_with(".webc") || name.contains("wasmer")))
            || name == "wasmer_bash"
        {
            return true;
        }
        let path = entry.path();
        if path.is_dir() && dir_mentions_bash(&path, depth + 1) {
            return true;
        }
    }
    false
}

/// Handle to a live `azci::door::Door` loopback HTTP/TLS policy proxy.
///
/// Note: `azci::door::Door` checks `rules.opens(host)` before invoking `Setup::allow_write`, so
/// hosts listed in `policy.network_write` are also added to `rules.asks` (allowing HTTP preflight
/// / read to those hosts at the Door layer), while `Setup::allow_write` strictly enforces
/// `active_policy().network_write` (falling back to the initial policy snapshot) for every
/// non-`GET`/`HEAD`/`OPTIONS` request and records blocked writes immediately into
/// `DetectedNeedsQueue`. Denied reads in `azci::door::Said::refused` are flushed when dropped
/// (or via [`Self::flush_refused`]).
pub struct DoorHandle {
    door: azci::door::Door,
    pass: Mutex<Option<azci::door::Pass>>,
    ca_cert_path: PathBuf,
    raw_word: String,
}

impl DoorHandle {
    pub fn addr(&self) -> SocketAddr {
        self.door.address()
    }

    pub fn proxy_url(&self) -> String {
        format!("http://azci:{}@{}", self.raw_word, self.door.address())
    }

    pub fn ca_cert_path(&self) -> &Path {
        &self.ca_cert_path
    }

    /// Environment variables directing `curl`, `git`, `node`, `python`, and `reqwest`
    /// through this `azci::door::Door` and trusting its ephemeral `RunCa` certificate.
    pub fn proxy_env(&self) -> Vec<(String, String)> {
        let url = self.proxy_url();
        let ca = self.ca_cert_path.display().to_string();
        vec![
            ("HTTP_PROXY".into(), url.clone()),
            ("HTTPS_PROXY".into(), url.clone()),
            ("ALL_PROXY".into(), url.clone()),
            ("http_proxy".into(), url.clone()),
            ("https_proxy".into(), url.clone()),
            ("all_proxy".into(), url),
            ("NO_PROXY".into(), String::new()),
            ("no_proxy".into(), String::new()),
            ("SSL_CERT_FILE".into(), ca.clone()),
            ("CURL_CA_BUNDLE".into(), ca.clone()),
            ("GIT_SSL_CAINFO".into(), ca.clone()),
            ("NODE_EXTRA_CA_CERTS".into(), ca.clone()),
            ("REQUESTS_CA_BUNDLE".into(), ca),
        ]
    }

    /// End the current Door step pass, record any `refused` hosts as `NetRead` access needs,
    /// and issue a fresh pass if `reopen` is true.
    pub fn flush_refused(&self, reopen: bool) {
        let old = self
            .pass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(pass) = old {
            let said = self.door.end(&pass);
            for line in said.refused {
                let host = line
                    .split(": ")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if !host.is_empty() && !line.contains("is not allowed for this job") {
                    record_access_need(AccessNeedKind::NetRead, &host, "azci-door");
                }
            }
        }
        if reopen
            && let Ok(next) = self
                .door
                .step(next_door_seq(), "kraut-sandbox", false, false)
        {
            *self
                .pass
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(next);
        }
    }
}

impl Drop for DoorHandle {
    fn drop(&mut self) {
        self.flush_refused(false);
        let _ = std::fs::remove_file(&self.ca_cert_path);
    }
}

fn next_door_seq() -> usize {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed) as usize
}

fn push_network_asks(access: &NetworkAccess, asks: &mut BTreeSet<azci::azci_json::Ask>) {
    match access {
        NetworkAccess::Off => {}
        NetworkAccess::AnyPublic => {
            asks.insert(azci::azci_json::Ask::Open {
                who: azci::azci_json::Who::Command,
            });
        }
        NetworkAccess::Allowlist(hosts) => {
            for raw in hosts {
                let host = raw.trim().trim_end_matches('.').to_ascii_lowercase();
                if host.is_empty() {
                    continue;
                }
                asks.insert(azci::azci_json::Ask::Allow {
                    who: azci::azci_json::Who::Command,
                    host: host.clone(),
                    classical: false,
                });
                // Match `NetworkAccess::allows_host`: `*.example.com` also allows bare `example.com`.
                if let Some(bare) = host.strip_prefix("*.")
                    && !bare.is_empty()
                {
                    asks.insert(azci::azci_json::Ask::Allow {
                        who: azci::azci_json::Who::Command,
                        host: bare.to_string(),
                        classical: false,
                    });
                }
            }
        }
    }
}

fn write_private_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    std::fs::write(path, content)
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Open an `azci::door::Door` loopback policy proxy when either `network_read` or `network_write`
/// is non-`Off` (or when `force` is requested by callers such as strict macOS `Bash` to capture
/// denied hosts into `DetectedNeedsQueue`).
pub fn open_door_proxy_if_needed(policy: &SandboxPolicy) -> Result<Option<DoorHandle>, String> {
    if !policy.network_read.is_open() && !policy.network_write.is_open() {
        return Ok(None);
    }
    open_door_proxy(policy).map(Some)
}

/// Unconditionally open an `azci::door::Door` policy proxy enforcing `policy` and live updates.
pub fn open_door_proxy(policy: &SandboxPolicy) -> Result<DoorHandle, String> {
    let mut asks = BTreeSet::new();
    push_network_asks(&policy.network_read, &mut asks);
    push_network_asks(&policy.network_write, &mut asks);

    let rules = azci::azci_json::Rules {
        asks,
        ..Default::default()
    }
    .of_job(&azci::azci_json::Who::Command);

    let (vault, _) =
        azci::door_secrets::Vault::new(&BTreeMap::new(), &BTreeMap::new(), BTreeSet::new())?;
    let world = azci::door_out::Web::new(&[])?;
    let fallback_write = policy.network_write.clone();
    let allow_write = Box::new(move |host: &str, _path: &str| -> bool {
        let allowed = match crate::sandbox::active_policy() {
            Some(p) => p.network_write.allows_host(host),
            None => fallback_write.allows_host(host),
        };
        if !allowed {
            record_access_need(AccessNeedKind::NetWrite, host, "azci-door");
        }
        allowed
    });

    let setup = azci::door::Setup {
        rules,
        vault: std::sync::Arc::new(vault),
        own: azci::door_own::Own::default(),
        provider: None,
        world: Box::new(world),
        log: None,
        token: String::new(),
        straight: false,
        public_only: true,
        allow_write: Some(allow_write),
    };

    let lifetime_secs = policy.timeout_secs.unwrap_or(3600).clamp(60, 86_400);
    let door = azci::door::Door::open("kraut-sandbox", lifetime_secs, setup)?;
    let seq = next_door_seq();
    let pass = door.step(seq, "kraut-sandbox", false, false)?;
    let raw_word = pass
        .word
        .strip_prefix("Bearer ")
        .unwrap_or(&pass.word)
        .to_string();

    let ca_cert_path = std::env::temp_dir().join(format!(
        "kraut-azci-door-ca-{}-{seq}.pem",
        std::process::id()
    ));
    write_private_file(&ca_cert_path, &door.certificate())?;

    Ok(DoorHandle {
        door,
        pass: Mutex::new(Some(pass)),
        ca_cert_path,
        raw_word,
    })
}

fn cache_policy_fingerprint(policy: &SandboxPolicy) -> String {
    format!(
        "{:?}|{:?}|{}",
        policy.network_read,
        policy.network_write,
        policy.timeout_secs.unwrap_or(0)
    )
}

struct CachedDoor {
    fingerprint: String,
    handle: DoorHandle,
}

fn live_door_slot() -> &'static Mutex<Option<CachedDoor>> {
    static DOOR: OnceLock<Mutex<Option<CachedDoor>>> = OnceLock::new();
    DOOR.get_or_init(|| Mutex::new(None))
}

/// Return `(proxy_addr, proxy_env)` from a shared `azci::door::Door`, automatically reopening the
/// Door when the policy's network rules change (for example after approving a host in `/sandbox`).
pub fn ensure_door_for_policy(
    policy: &SandboxPolicy,
    force_when_closed: bool,
) -> Result<Option<DoorEndpoint>, String> {
    if !force_when_closed && !policy.network_read.is_open() && !policy.network_write.is_open() {
        return Ok(None);
    }
    let fp = cache_policy_fingerprint(policy);
    let mut slot = live_door_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let needs_reopen = slot.as_ref().is_none_or(|cached| cached.fingerprint != fp);
    if needs_reopen {
        let handle = open_door_proxy(policy)?;
        *slot = Some(CachedDoor {
            fingerprint: fp,
            handle,
        });
    }
    Ok(slot
        .as_ref()
        .map(|cached| (cached.handle.addr(), cached.handle.proxy_env())))
}

/// Flush any pending refused-host entries recorded by the shared live `Door`.
pub fn flush_live_door_refused() {
    if let Ok(slot) = live_door_slot().lock()
        && let Some(cached) = slot.as_ref()
    {
        cached.handle.flush_refused(true);
    }
}

enum StreamChunk {
    Line(String),
    StderrLine(String),
    Done,
}

fn stream_child_with_timeout(
    mut child: Child,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
    on_line: &mut dyn FnMut(&str),
) -> Result<(i32, String, bool, bool), String> {
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<StreamChunk>();

    let tx_out = tx.clone();
    let out_handle = std::thread::spawn(move || {
        if let Some(stream) = stdout {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let _ = tx_out.send(StreamChunk::Line(line));
            }
        }
        let _ = tx_out.send(StreamChunk::Done);
    });

    let tx_err = tx;
    let err_handle = std::thread::spawn(move || {
        if let Some(stream) = stderr {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let _ = tx_err.send(StreamChunk::StderrLine(line));
            }
        }
        let _ = tx_err.send(StreamChunk::Done);
    });

    let deadline = Instant::now() + timeout;
    let mut done_count = 0usize;
    let mut timed_out = false;
    let mut cancelled = false;
    let mut stderr_buf = String::new();

    while done_count < 2 {
        if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            let _ = child.kill();
            cancelled = true;
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            timed_out = true;
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(StreamChunk::Line(line)) => on_line(&line),
            Ok(StreamChunk::StderrLine(line)) => {
                stderr_buf.push_str(&line);
                stderr_buf.push('\n');
                on_line(&line);
            }
            Ok(StreamChunk::Done) => done_count += 1,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("failed waiting for child process: {e}"))?;
    let _ = out_handle.join();
    let _ = err_handle.join();
    let code = if cancelled {
        130
    } else if timed_out {
        124
    } else {
        status.code().unwrap_or(-1)
    };
    Ok((code, stderr_buf, timed_out, cancelled))
}

fn wasmer_read_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    for var in ["WASMER_DIR", "WASMER_CACHE_DIR"] {
        if let Ok(val) = std::env::var(var)
            && !val.trim().is_empty()
        {
            let p = PathBuf::from(val);
            if p.exists() {
                dirs_out.push(p);
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        for rel in [".wasmer", ".azci"] {
            let p = home.join(rel);
            if p.exists() && !dirs_out.contains(&p) {
                dirs_out.push(p);
            }
        }
    }
    dirs_out
}

fn spawn_wasix_with_azci(
    wasmer_bin: &Path,
    cmd: &str,
    work_dir: &Path,
    policy: &SandboxPolicy,
    door: Option<(SocketAddr, &[(String, String)])>,
    vars_file: &Path,
) -> Result<Child, String> {
    let mut guest_vars = Vec::new();
    for key in &policy.allowed_env {
        if key != "PATH"
            && let Ok(val) = std::env::var(key)
        {
            guest_vars.push((key.clone(), val));
        }
    }
    guest_vars.push(("PATH".into(), azci::runner::GUEST_PATH.to_string()));
    if let Some((_, penv)) = door {
        guest_vars.extend(penv.iter().cloned());
    }
    let cache_val = policy.cache_url.as_deref().unwrap_or("off");
    guest_vars.retain(|(k, _)| k != "AZCI_CACHE_REMOTE");
    guest_vars.push(("AZCI_CACHE_REMOTE".to_string(), cache_val.to_string()));

    let spec = azci::job::Spec {
        command: cmd.to_string(),
        memory_mb: policy.memory_limit_mb,
        variables: guest_vars,
        ..Default::default()
    };
    let mut args = azci::runner::wasmer_line(Some(work_dir), &spec, None, vars_file)?;
    if !policy.allows_network()
        && !args.iter().any(|a| a == "--offline")
        && let Some(pos) = args.iter().position(|a| a == "wasmer/bash")
    {
        args.insert(pos + 1, "--offline".to_string());
    }

    let lock = match azci::engine_lock::Lock::with(azci::engine_lock::Setting::On) {
        Ok(l) => l,
        Err(refusal) => {
            if policy.mode == SandboxMode::Strict {
                return Err(refusal.to_string());
            }
            azci::engine_lock::Lock::Off
        }
    };

    let mut read_dirs = wasmer_read_dirs();
    if let Some((_, penv)) = door {
        for (k, v) in penv {
            if k == "SSL_CERT_FILE" {
                let p = PathBuf::from(v);
                if p.exists() && !read_dirs.contains(&p) {
                    read_dirs.push(p);
                }
            }
        }
    }
    let reach = azci::engine_lock::Reach {
        lock,
        read: read_dirs,
        write: vec![work_dir.to_path_buf()],
        named: Vec::new(),
        kept: azci::engine_lock::Kept {
            from_all: secret_paths_to_hide(),
            jobs: None,
        },
        net: door.map_or(azci::engine_lock::Net::Closed, |(addr, _)| {
            azci::engine_lock::Net::Door(addr)
        }),
        loopback: None,
        services: Vec::new(),
        cache: None,
    };

    let engine = azci::engine::WasmerChild::new(wasmer_bin);
    let mut start = azci::engine::Runtime::command(&engine, &args, &reach)?;
    {
        let c = start.command();
        // Keep minimal host runtime vars so Wasmer locates its own cached webc artifacts.
        for key in [
            "HOME",
            "PATH",
            "TMPDIR",
            "WASMER_DIR",
            "WASMER_CACHE_DIR",
            "LANG",
            "LC_ALL",
            "TERM",
        ] {
            if let Ok(val) = std::env::var(key) {
                c.env(key, val);
            }
        }
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    }
    start.spawn().map(|running| running.child).map_err(|e| {
        format!(
            "failed to spawn WASIX runtime ({}): {e}",
            wasmer_bin.display()
        )
    })
}

/// Run a local shell command inside `azci`'s `WasmerChild` (when `prefer_wasix`, `wasmer`, and
/// cached `wasmer/bash` are available), falling back cleanly to Kraut's OS sandbox overlay.
pub fn run_local_sandboxed_streaming(
    cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunOutcome, String> {
    run_local_sandboxed_streaming_cancelable(cmd, cwd, policy, None, on_line)
}

/// Cancelable variant of [`run_local_sandboxed_streaming`].
///
/// Refuses to run unsandboxed in [`SandboxMode::Strict`] when opening the Door proxy fails with
/// network access enabled, or when `EnvScrubOnly` is the only available backend and
/// `KRAUT_ALLOW_UNSANDBOXED != "1"`. Polls `cancel` roughly every 50 ms and kills the child on
/// cancellation.
pub fn run_local_sandboxed_streaming_cancelable(
    cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    cancel: Option<&Arc<AtomicBool>>,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunOutcome, String> {
    for (kind, target) in prescan_shell_command(cmd, policy) {
        record_access_need(kind, &target, "run-prescan");
    }

    let backend = detect_backend();
    let allow_unsandboxed = std::env::var("KRAUT_ALLOW_UNSANDBOXED").ok().as_deref() == Some("1");
    let will_try_wasix =
        policy.prefer_wasix && detect_wasmer_bin().is_some() && has_cached_wasmer_bash();
    if policy.mode == SandboxMode::Strict
        && matches!(backend, crate::sandbox::SandboxBackend::EnvScrubOnly)
        && !will_try_wasix
        && !allow_unsandboxed
    {
        let msg = "Sandbox mode is 'strict' but only EnvScrubOnly backend is available (install bubblewrap/sandbox-exec, switch to `/sandbox auto`, or set KRAUT_ALLOW_UNSANDBOXED=1)."
            .to_string();
        on_line(&format!("[kraut] {msg}"));
        return Err(msg);
    }

    let overlay: Option<OverlayPaths> = if policy.overlay_cwd {
        let session = format!("run-{}", std::process::id());
        Some(prepare_overlay(&session, cwd)?)
    } else {
        None
    };

    let force_door = cfg!(target_os = "macos") && policy.mode == SandboxMode::Strict;
    let door_handle = if force_door
        || policy.network_read.is_open()
        || policy.network_write.is_open()
    {
        match open_door_proxy(policy) {
            Ok(handle) => Some(handle),
            Err(err) => {
                if policy.mode == SandboxMode::Strict && policy.allows_network() {
                    let msg = format!(
                        "[kraut] refusing to run in strict mode: failed to open Door network proxy: {err}"
                    );
                    on_line(&msg);
                    return Err(msg);
                }
                on_line(&format!(
                    "[kraut] warning: Door network proxy unavailable ({err}); continuing without Door proxy"
                ));
                None
            }
        }
    } else {
        None
    };
    let proxy_addr = door_handle.as_ref().map(DoorHandle::addr);
    let proxy_env = door_handle
        .as_ref()
        .map(DoorHandle::proxy_env)
        .unwrap_or_default();

    let work_dir = match overlay.as_ref() {
        Some(ov) if ov.is_cow_clone => ov.merged_dir.as_path(),
        _ => cwd,
    };

    let vars_file = std::env::temp_dir().join(format!(
        "kraut-wasix-env-{}-{}.env",
        std::process::id(),
        next_door_seq()
    ));
    let mut created_vars_file = false;

    let (child, engine, notice) = if will_try_wasix && let Some(wasmer_bin) = detect_wasmer_bin() {
        let door_ref = proxy_addr.map(|addr| (addr, proxy_env.as_slice()));
        let spawned =
            spawn_wasix_with_azci(&wasmer_bin, cmd, work_dir, policy, door_ref, &vars_file);
        created_vars_file = true;
        match spawned {
            Ok(c) => (c, RunEngine::Wasix, None),
            Err(wasix_err) => {
                let _ = std::fs::remove_file(&vars_file);
                created_vars_file = false;
                if policy.mode == SandboxMode::Strict
                    && matches!(backend, crate::sandbox::SandboxBackend::EnvScrubOnly)
                    && !allow_unsandboxed
                {
                    let msg = format!(
                        "WASIX launch failed ({wasix_err}) and strict mode forbids EnvScrubOnly fallback (set KRAUT_ALLOW_UNSANDBOXED=1 to override)."
                    );
                    on_line(&format!("[kraut] {msg}"));
                    return Err(msg);
                }
                if let Some(caveat) = crate::sandbox::sandbox_network_caveat(policy, &backend) {
                    on_line(&format!("[kraut] {caveat}"));
                }
                let mut fallback_cmd = build_sandboxed_std_shell_with_policy(
                    cmd,
                    cwd,
                    policy,
                    proxy_addr,
                    &proxy_env,
                    overlay.as_ref(),
                )?;
                fallback_cmd
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                let c = fallback_cmd
                    .spawn()
                    .map_err(|e| format!("failed to spawn OS sandbox shell: {e}"))?;
                (
                    c,
                    RunEngine::OsSandbox(backend.label().to_string()),
                    Some(format!(
                        "WASIX launch failed ({wasix_err}) — ran in OS sandbox overlay"
                    )),
                )
            }
        }
    } else {
        if let Some(caveat) = crate::sandbox::sandbox_network_caveat(policy, &backend) {
            on_line(&format!("[kraut] {caveat}"));
        }
        let mut fallback_cmd = build_sandboxed_std_shell_with_policy(
            cmd,
            cwd,
            policy,
            proxy_addr,
            &proxy_env,
            overlay.as_ref(),
        )?;
        fallback_cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let c = fallback_cmd
            .spawn()
            .map_err(|e| format!("failed to spawn OS sandbox shell: {e}"))?;
        let note = policy
            .prefer_wasix
            .then(|| "WASIX runtime not installed — ran in OS sandbox overlay".to_string());
        (c, RunEngine::OsSandbox(backend.label().to_string()), note)
    };

    let timeout = policy.effective_timeout(None);
    let stream_res = stream_child_with_timeout(child, timeout, cancel, on_line);
    if created_vars_file {
        let _ = std::fs::remove_file(&vars_file);
    }
    let (exit_code, stderr_buf, timed_out, cancelled) = stream_res?;
    if cancelled {
        on_line("[kraut] command cancelled");
    } else if timed_out {
        on_line(&format!(
            "[kraut] command timed out after {}s",
            timeout.as_secs()
        ));
    }

    let mut detected_needs = scan_stderr_for_denials(&stderr_buf, "run");
    if let Some(door) = door_handle {
        door.flush_refused(false);
        drop(door);
    }

    let (overlay_modified, overlay_root) = match overlay.as_ref() {
        Some(ov) => (
            overlay_modified_files(ov).unwrap_or_default(),
            Some(ov.root_dir.clone()),
        ),
        None => (Vec::new(), None),
    };

    // Include any new needs recorded by the Door during this run.
    let all_needs = crate::sandbox::list_access_needs();
    for n in all_needs {
        if n.source == "azci-door" && !detected_needs.iter().any(|d| d.id == n.id) {
            detected_needs.push(n);
        }
    }

    Ok(RunOutcome {
        exit_code,
        engine,
        overlay_modified,
        overlay_root,
        overlay,
        detected_needs,
        notice,
    })
}

/// Spawn `std::env::current_exe() __azci <args...>` to run the compiled-in `azci` library in a
/// captured child process so TUI output stays clean and zero external `azci` binary is needed.
pub fn run_azci_via_self_streaming(
    args: &[String],
    cwd: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunOutcome, String> {
    run_azci_via_self_streaming_with_policy(args, cwd, None, None, on_line)
}

/// Policy-aware, cancelable variant of [`run_azci_via_self_streaming`].
///
/// When `policy` is `Some(p)`, forwards `AZCI_CACHE_REMOTE` (`p.cache_url` or `"off"`), sets
/// `AZCI_SECRETS_OFF=1` and removes `AZCI_SECRETS_STORE` when `p.secrets_store` is `None`, and
/// sets `AZCI_SECRETS_STORE=<s>` when `p.secrets_store` is `Some(s)`. Polls `cancel` roughly
/// every 50 ms and kills the child on cancellation.
pub fn run_azci_via_self_streaming_with_policy(
    args: &[String],
    cwd: &Path,
    policy: Option<&SandboxPolicy>,
    cancel: Option<&Arc<AtomicBool>>,
    on_line: &mut dyn FnMut(&str),
) -> Result<RunOutcome, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("failed to locate current executable for __azci: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg("__azci")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(p) = policy {
        let cache_val = p.cache_url.as_deref().unwrap_or("off");
        cmd.env("AZCI_CACHE_REMOTE", cache_val);
        match p.secrets_store.as_deref() {
            Some(store) if !store.trim().is_empty() => {
                cmd.env_remove("AZCI_SECRETS_OFF");
                cmd.env("AZCI_SECRETS_STORE", store);
            }
            _ => {
                cmd.env("AZCI_SECRETS_OFF", "1");
                cmd.env_remove("AZCI_SECRETS_STORE");
            }
        }
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn __azci subprocess: {e}"))?;
    let (exit_code, stderr_buf, timed_out, cancelled) =
        stream_child_with_timeout(child, Duration::from_secs(900), cancel, on_line)?;
    if cancelled {
        on_line("[kraut] __azci workflow cancelled");
    } else if timed_out {
        on_line("[kraut] __azci workflow timed out after 900s");
    }
    let detected_needs = scan_stderr_for_denials(&stderr_buf, "azci");
    Ok(RunOutcome {
        exit_code,
        engine: RunEngine::Azci {
            args: args.to_vec(),
        },
        overlay_modified: Vec::new(),
        overlay_root: None,
        overlay: None,
        detected_needs,
        notice: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_run_target_distinguishes_ci_and_local_commands() {
        assert_eq!(classify_run_target(""), RunTarget::Usage);
        assert_eq!(classify_run_target("   "), RunTarget::Usage);
        assert_eq!(
            classify_run_target("ci"),
            RunTarget::Ci {
                event: "ci:push".into(),
                raw: "ci".into()
            }
        );
        assert_eq!(
            classify_run_target("ci:pr"),
            RunTarget::Ci {
                event: "ci:pr".into(),
                raw: "ci:pr".into()
            }
        );
        assert_eq!(
            classify_run_target(".github/workflows/test.yml --job unit"),
            RunTarget::Ci {
                event: ".github/workflows/test.yml".into(),
                raw: ".github/workflows/test.yml --job unit".into()
            }
        );
        assert_eq!(
            classify_run_target("cargo test --offline"),
            RunTarget::LocalSandbox {
                cmd: "cargo test --offline".into()
            }
        );
    }

    #[test]
    fn detect_azci_network_respects_policy_override() {
        let mut policy = SandboxPolicy::locked_for_cwd(Path::new("/tmp"));
        policy.azci_network = Some("studio".into());
        assert_eq!(
            detect_azci_network(Path::new("/nonexistent"), &policy),
            AzciNetworkChoice::Configured("studio".into())
        );
    }

    #[test]
    fn classify_azci_error_detects_payment_runners_and_vault() {
        let mut policy = SandboxPolicy::locked_for_cwd(Path::new("/tmp"));

        let pay = classify_azci_error(
            "HTTP 402 insufficient credits; top up at https://pay.azlin.io/topup.",
            &policy,
        )
        .expect("payment prompt");
        assert_eq!(pay.kind, AzciActionKind::PaymentRequired);
        assert_eq!(pay.url.as_deref(), Some("https://pay.azlin.io/topup"));
        assert_eq!(pay.options.len(), 3);

        let pay_default = classify_azci_error("quota exceeded for workspace", &policy)
            .expect("default billing url");
        assert_eq!(pay_default.url.as_deref(), Some("https://azlin.io/billing"));

        let runners = classify_azci_error("error: no online member answered", &policy)
            .expect("no runners prompt");
        assert_eq!(runners.kind, AzciActionKind::NoRunners);
        assert_eq!(runners.url, None);
        assert_eq!(runners.options.len(), 3);

        let vault = classify_azci_error("401 unauthenticated", &policy).expect("vault prompt");
        assert_eq!(vault.kind, AzciActionKind::VaultRequired);
        assert_eq!(vault.options.len(), 3);

        policy.secrets_store = Some("azlin".into());
        assert!(classify_azci_error("401 unauthenticated", &policy).is_none());
        let vault_explicit = classify_azci_error("vault secret store locked (401)", &policy)
            .expect("explicit vault prompt");
        assert_eq!(vault_explicit.kind, AzciActionKind::VaultRequired);

        assert!(classify_azci_error("error code 4028 in build script", &policy).is_none());
        assert!(classify_azci_error("compiled cleanly", &policy).is_none());
    }
}
