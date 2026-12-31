//! Pure-safe OS sandboxing for shell commands (`Bash` tool) and `/run`, reusing `azlin-azci` (`azci`).
//!
//! Because Kraut Code enforces `#![forbid(unsafe_code)]`, this module uses OS-native
//! unprivileged sandbox wrappers instead of raw `libc::syscall`:
//! - **macOS**: `sandbox-exec` (Seatbelt SBPL profile) — blocks writes outside `cwd`/overlay + `/tmp`,
//!   restricts network access and reads in `Strict` mode, and blocks reads of sensitive secret paths
//!   (`~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kraut/key-index.json`, `~/.config/kraut/key`, `~/.netrc`).
//! - **Linux**: `bwrap` (Bubblewrap) when installed — read-only root, overlay or writable `cwd` + `/tmp`,
//!   masked secret directories via `--tmpfs`, `--unshare-pid`, optional `--unshare-net`, `--cap-drop ALL`,
//!   `--die-with-parent`, `--new-session`.
//! - **All OSes**: scrubs sensitive provider API key env vars (and applies an explicit allowlist via
//!   `env_clear()` in `Strict` mode).
//! - Reuses `azci::shell::commands` and `azci::door_reach::{hosts_of, host_of_authority}` for shell
//!   command host extraction, and pairs with `crate::azci_bridge` for `azci::door::Door` and WASIX.

use kraut_config::settings::{NetworkPolicySettings, SandboxSettings};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, UNIX_EPOCH};
use tokio::process::Command;

/// Sandbox enforcement level for the `Bash` tool and `/run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SandboxMode {
    /// Disable OS sandbox wrapper (legacy unsandboxed shell).
    Off,
    /// Scrub sensitive env vars and apply OS sandbox (Seatbelt / Bubblewrap) when available.
    #[default]
    Auto,
    /// Refuse to execute if no OS sandbox backend (`sandbox-exec` / `bwrap`) is available,
    /// and enforce strict read/write/env/network policy restrictions.
    Strict,
}

impl SandboxMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Auto => "auto",
            Self::Strict => "strict",
        }
    }
}

impl std::fmt::Display for SandboxMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for SandboxMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "disabled" | "none" => Ok(Self::Off),
            "auto" | "on" | "default" => Ok(Self::Auto),
            "strict" | "require" => Ok(Self::Strict),
            other => Err(format!(
                "invalid sandbox mode '{other}' (expected: off, auto, strict)"
            )),
        }
    }
}

fn sandbox_override() -> &'static RwLock<Option<SandboxMode>> {
    static MODE: OnceLock<RwLock<Option<SandboxMode>>> = OnceLock::new();
    MODE.get_or_init(|| RwLock::new(None))
}

pub fn set_sandbox_mode(mode: SandboxMode) {
    if let Ok(mut g) = sandbox_override().write() {
        *g = Some(mode);
    }
    if let Ok(mut p) = active_policy_store().write()
        && let Some(policy) = p.as_mut()
    {
        policy.mode = mode;
    }
}

pub fn current_sandbox_mode() -> SandboxMode {
    if let Ok(g) = sandbox_override().read()
        && let Some(m) = *g
    {
        return m;
    }
    std::env::var("KRAUT_SANDBOX_MODE")
        .ok()
        .and_then(|s| s.parse::<SandboxMode>().ok())
        .unwrap_or(SandboxMode::Auto)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxBackend {
    MacosSeatbelt(PathBuf),
    LinuxBwrap(PathBuf),
    EnvScrubOnly,
}

impl SandboxBackend {
    pub fn label(&self) -> &'static str {
        match self {
            Self::MacosSeatbelt(_) => "macos-seatbelt (sandbox-exec)",
            Self::LinuxBwrap(_) => "linux-bubblewrap (bwrap)",
            Self::EnvScrubOnly => "env-scrub-only (no sandbox-exec/bwrap found)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SandboxStatus {
    pub mode: SandboxMode,
    pub backend: SandboxBackend,
    pub yama_ptrace_scope: Option<u32>,
    pub hidden_paths: Vec<PathBuf>,
    pub scrubbed_env_vars: Vec<String>,
}

/// Outbound network access mode for either read (`GET`/`HEAD`/`OPTIONS`) or write methods.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkAccess {
    #[default]
    Off,
    Allowlist(Vec<String>),
    AnyPublic,
}

impl NetworkAccess {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn allows_host(&self, host: &str) -> bool {
        let Some(norm) = normalize_host(host) else {
            return false;
        };
        match self {
            Self::Off => false,
            Self::AnyPublic => !is_private_or_loopback_host(&norm),
            Self::Allowlist(patterns) => patterns.iter().any(|raw| {
                let pat = raw.trim().trim_end_matches('.').to_ascii_lowercase();
                if pat.is_empty() {
                    return false;
                }
                if let Some(suffix) = pat.strip_prefix("*.") {
                    if suffix.is_empty() {
                        return false;
                    }
                    norm == suffix
                        || (norm.len() > suffix.len()
                            && norm.ends_with(suffix)
                            && norm.as_bytes().get(norm.len() - suffix.len() - 1) == Some(&b'.'))
                } else {
                    norm == pat
                }
            }),
        }
    }

    pub fn allow_host(&mut self, host: &str) {
        let Some(norm) = normalize_host(host) else {
            return;
        };
        match self {
            Self::Off => *self = Self::Allowlist(vec![norm]),
            Self::Allowlist(list) => {
                if !list.iter().any(|existing| {
                    existing.trim().trim_end_matches('.').to_ascii_lowercase() == norm
                }) {
                    list.push(norm);
                }
            }
            Self::AnyPublic => {}
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Off => "off".to_string(),
            Self::AnyPublic => "any-public".to_string(),
            Self::Allowlist(list) if list.is_empty() => "off".to_string(),
            Self::Allowlist(list) => format!("allow({}): {}", list.len(), list.join(", ")),
        }
    }

    pub fn from_settings(s: &NetworkPolicySettings) -> Self {
        match s {
            NetworkPolicySettings::Off => Self::Off,
            NetworkPolicySettings::Allowlist(list) => Self::Allowlist(list.clone()),
            NetworkPolicySettings::AnyPublic => Self::AnyPublic,
        }
    }

    pub fn to_settings(&self) -> NetworkPolicySettings {
        match self {
            Self::Off => NetworkPolicySettings::Off,
            Self::Allowlist(list) => NetworkPolicySettings::Allowlist(list.clone()),
            Self::AnyPublic => NetworkPolicySettings::AnyPublic,
        }
    }
}

fn normalize_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\\') {
        return None;
    }
    let without_auth = trimmed.rsplit('@').next().unwrap_or(trimmed);
    let host_part = if let Some(rest) = without_auth.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if without_auth.matches(':').count() == 1 {
        without_auth.split(':').next().unwrap_or(without_auth)
    } else {
        without_auth
    };
    let norm = host_part.trim().trim_end_matches('.').to_ascii_lowercase();
    (!norm.is_empty()).then_some(norm)
}

fn is_private_or_loopback_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip.to_canonical() {
            IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            IpAddr::V6(v6) => {
                let s = v6.segments();
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (s[0] & 0xfe00) == 0xfc00
                    || (s[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Kind of blocked or missing capability detected during execution or pre-scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessNeedKind {
    PathRead,
    PathWrite,
    EnvVar,
    NetRead,
    NetWrite,
    Port,
}

impl AccessNeedKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::PathRead => "path:read",
            Self::PathWrite => "path:write",
            Self::EnvVar => "env",
            Self::NetRead => "net:read",
            Self::NetWrite => "net:write",
            Self::Port => "port",
        }
    }
}

/// A runtime or static-prescan access request surfaced in `/sandbox`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessNeed {
    pub id: u64,
    pub kind: AccessNeedKind,
    pub target: String,
    pub source: String,
    pub count: usize,
    pub allowed: Option<bool>,
}

const MAX_ACCESS_NEEDS: usize = 256;

#[derive(Default)]
struct DetectedNeedsQueue {
    next_id: u64,
    items: Vec<AccessNeed>,
}

fn access_needs_queue() -> &'static Mutex<DetectedNeedsQueue> {
    static QUEUE: OnceLock<Mutex<DetectedNeedsQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(DetectedNeedsQueue::default()))
}

fn normalize_need_target(kind: AccessNeedKind, target: &str) -> String {
    let trimmed = target.trim();
    match kind {
        AccessNeedKind::NetRead | AccessNeedKind::NetWrite => {
            normalize_host(trimmed).unwrap_or_else(|| trimmed.to_ascii_lowercase())
        }
        AccessNeedKind::Port => trimmed
            .rsplit(':')
            .next()
            .unwrap_or(trimmed)
            .trim()
            .to_string(),
        _ => trimmed.to_string(),
    }
}

/// Record a blocked or needed capability (deduplicated by `(kind, target)`).
pub fn record_access_need(kind: AccessNeedKind, target: &str, source: &str) -> AccessNeed {
    let norm = normalize_need_target(kind, target);
    let mut q = access_needs_queue()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(existing) = q
        .items
        .iter_mut()
        .find(|n| n.kind == kind && n.target == norm)
    {
        existing.count = existing.count.saturating_add(1);
        if existing.source.is_empty() && !source.is_empty() {
            existing.source = source.to_string();
        }
        return existing.clone();
    }
    if q.items.len() >= MAX_ACCESS_NEEDS {
        if let Some(idx) = q.items.iter().position(|n| n.allowed.is_some()) {
            q.items.remove(idx);
        } else {
            q.items.remove(0);
        }
    }
    q.next_id = q.next_id.saturating_add(1);
    let entry = AccessNeed {
        id: q.next_id,
        kind,
        target: norm,
        source: source.to_string(),
        count: 1,
        allowed: None,
    };
    q.items.push(entry.clone());
    entry
}

pub fn list_access_needs() -> Vec<AccessNeed> {
    access_needs_queue()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .items
        .clone()
}

pub fn pending_access_needs_count() -> usize {
    access_needs_queue()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .items
        .iter()
        .filter(|n| n.allowed.is_none())
        .count()
}

pub fn resolve_access_need(id: u64, allow: bool, persist_to_policy: bool) -> Option<AccessNeed> {
    let resolved = {
        let mut q = access_needs_queue()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let item = q.items.iter_mut().find(|n| n.id == id)?;
        item.allowed = Some(allow);
        item.clone()
    };
    // Lock released before updating active policy to avoid lock-order deadlocks.
    if allow && persist_to_policy {
        let cwd = std::env::current_dir().unwrap_or_default();
        update_active_policy(&cwd, |policy| {
            policy.allow_need(resolved.kind, &resolved.target);
        });
    }
    Some(resolved)
}

pub fn clear_access_needs() {
    let mut q = access_needs_queue()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    q.items.clear();
}

/// Default shared build cache endpoint (matches `azci`'s `AZCI_CACHE_REMOTE` default).
pub const DEFAULT_CACHE_URL: &str = "https://cache.azlin.io";

/// Complete live policy governing `--safely-skip-permissions`, `/sandbox`, `tools.rs`, and `/run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxPolicy {
    pub mode: SandboxMode,
    pub overlay_cwd: bool,
    pub read_paths: Vec<PathBuf>,
    pub write_paths: Vec<PathBuf>,
    pub allowed_env: Vec<String>,
    pub network_read: NetworkAccess,
    pub network_write: NetworkAccess,
    pub open_ports: Vec<u16>,
    pub cpu_limit_pct: Option<u32>,
    pub memory_limit_mb: Option<u64>,
    pub timeout_secs: Option<u64>,
    pub prefer_wasix: bool,
    pub azci_network: Option<String>,
    pub secrets_store: Option<String>,
    pub secrets_read_only: bool,
    pub cache_url: Option<String>,
}

fn normalize_optional_setting(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("none")
    {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

impl SandboxPolicy {
    /// Strict locked-down baseline for `--safely-skip-permissions`.
    pub fn locked_for_cwd(_cwd: &Path) -> Self {
        Self {
            mode: SandboxMode::Strict,
            overlay_cwd: true,
            read_paths: Vec::new(),
            write_paths: Vec::new(),
            allowed_env: vec![
                "PATH".into(),
                "LANG".into(),
                "LC_ALL".into(),
                "TERM".into(),
                "TMPDIR".into(),
                "HOME".into(),
            ],
            network_read: NetworkAccess::Off,
            network_write: NetworkAccess::Off,
            open_ports: Vec::new(),
            cpu_limit_pct: None,
            memory_limit_mb: Some(2048),
            timeout_secs: Some(120),
            prefer_wasix: true,
            azci_network: None,
            secrets_store: None,
            secrets_read_only: true,
            cache_url: Some(DEFAULT_CACHE_URL.to_string()),
        }
    }

    /// Build a live policy from persisted `SandboxSettings`, defaulting `mode` to
    /// `current_sandbox_mode()` when unspecified so legacy configs remain backward-compatible.
    pub fn from_settings(s: &SandboxSettings, cwd: &Path) -> Self {
        let mut policy = Self::locked_for_cwd(cwd);
        policy.mode = s
            .mode
            .as_deref()
            .and_then(|m| m.parse::<SandboxMode>().ok())
            .unwrap_or_else(current_sandbox_mode);
        if let Some(ov) = s.overlay_cwd {
            policy.overlay_cwd = ov;
        }
        if !s.read_paths.is_empty() {
            policy.read_paths = s.read_paths.iter().map(|p| expand_tilde(p)).collect();
        }
        if !s.write_paths.is_empty() {
            policy.write_paths = s.write_paths.iter().map(|p| expand_tilde(p)).collect();
        }
        if !s.allowed_env.is_empty() {
            policy.allowed_env = s.allowed_env.clone();
        }
        if let Some(ref nr) = s.network_read {
            policy.network_read = NetworkAccess::from_settings(nr);
        }
        if let Some(ref nw) = s.network_write {
            policy.network_write = NetworkAccess::from_settings(nw);
        }
        if !s.open_ports.is_empty() {
            policy.open_ports = s.open_ports.clone();
        }
        if s.cpu_limit_pct.is_some() {
            policy.cpu_limit_pct = s.cpu_limit_pct;
        }
        if s.memory_limit_mb.is_some() {
            policy.memory_limit_mb = s.memory_limit_mb;
        }
        if s.timeout_secs.is_some() {
            policy.timeout_secs = s.timeout_secs;
        }
        if let Some(pw) = s.prefer_wasix {
            policy.prefer_wasix = pw;
        }
        if s.azci_network.is_some() {
            policy.azci_network = s.azci_network.clone();
        }
        if let Some(ref store) = s.secrets_store {
            policy.secrets_store = normalize_optional_setting(store);
        }
        if let Some(ro) = s.secrets_read_only {
            policy.secrets_read_only = ro;
        }
        if let Some(ref url) = s.cache_url {
            policy.cache_url = normalize_optional_setting(url).filter(|u| u != "0");
        }
        policy
    }

    pub fn to_settings(&self) -> SandboxSettings {
        SandboxSettings {
            mode: Some(self.mode.as_str().to_string()),
            overlay_cwd: Some(self.overlay_cwd),
            read_paths: self
                .read_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            write_paths: self
                .write_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            allowed_env: self.allowed_env.clone(),
            network_read: Some(self.network_read.to_settings()),
            network_write: Some(self.network_write.to_settings()),
            open_ports: self.open_ports.clone(),
            cpu_limit_pct: self.cpu_limit_pct,
            memory_limit_mb: self.memory_limit_mb,
            timeout_secs: self.timeout_secs,
            prefer_wasix: Some(self.prefer_wasix),
            azci_network: self.azci_network.clone(),
            secrets_store: Some(
                self.secrets_store
                    .clone()
                    .unwrap_or_else(|| "off".to_string()),
            ),
            secrets_read_only: Some(self.secrets_read_only),
            cache_url: Some(self.cache_url.clone().unwrap_or_else(|| "off".to_string())),
        }
    }

    /// Concise display label for the configured secrets store (`"off"`, `"ro:<name>"`, `"rw:<name>"`).
    pub fn secrets_label(&self) -> String {
        match self
            .secrets_store
            .as_deref()
            .and_then(normalize_optional_setting)
        {
            Some(name) if self.secrets_read_only => format!("ro:{name}"),
            Some(name) => format!("rw:{name}"),
            None => "off".to_string(),
        }
    }

    /// Concise display label for the build cache URL (`"cache.azlin.io"` or `"off"`).
    pub fn cache_label(&self) -> String {
        match self
            .cache_url
            .as_deref()
            .and_then(normalize_optional_setting)
            .filter(|u| u != "0")
        {
            Some(url) => {
                let without_scheme = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .unwrap_or(&url);
                without_scheme.trim_end_matches('/').to_string()
            }
            None => "off".to_string(),
        }
    }

    /// Concise display label for sandbox enforcement mode (`"on"`, `"auto"`, `"off"`).
    pub fn wasm_sandbox_label(&self) -> &'static str {
        match self.mode {
            SandboxMode::Strict => "on",
            SandboxMode::Auto => "auto",
            SandboxMode::Off => "off",
        }
    }

    pub fn allows_network(&self) -> bool {
        self.network_read.is_open() || self.network_write.is_open() || !self.open_ports.is_empty()
    }

    /// Grant a detected capability immediately on this policy.
    pub fn allow_need(&mut self, kind: AccessNeedKind, target: &str) {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return;
        }
        match kind {
            AccessNeedKind::PathRead => {
                let p = expand_tilde(trimmed);
                if !self.read_paths.contains(&p) {
                    self.read_paths.push(p);
                }
            }
            AccessNeedKind::PathWrite => {
                let p = expand_tilde(trimmed);
                if !self.write_paths.contains(&p) {
                    self.write_paths.push(p);
                }
            }
            AccessNeedKind::EnvVar => {
                let var = trimmed.trim_start_matches('$').to_string();
                if !var.is_empty() && !self.allowed_env.contains(&var) {
                    self.allowed_env.push(var);
                }
            }
            AccessNeedKind::NetRead => {
                self.network_read.allow_host(trimmed);
            }
            AccessNeedKind::NetWrite => {
                self.network_write.allow_host(trimmed);
            }
            AccessNeedKind::Port => {
                let port_str = trimmed.rsplit(':').next().unwrap_or(trimmed);
                if let Ok(port) = port_str.parse::<u16>()
                    && !self.open_ports.contains(&port)
                {
                    self.open_ports.push(port);
                    self.open_ports.sort_unstable();
                }
            }
        }
    }

    /// Effective wall-clock timeout, bounded to `600_000` ms.
    pub fn effective_timeout(&self, requested_ms: Option<u64>) -> Duration {
        let ms = requested_ms
            .or_else(|| self.timeout_secs.map(|s| s.saturating_mul(1000)))
            .unwrap_or(120_000)
            .clamp(1_000, 600_000);
        Duration::from_millis(ms)
    }
}

fn active_policy_store() -> &'static RwLock<Option<SandboxPolicy>> {
    static POLICY: OnceLock<RwLock<Option<SandboxPolicy>>> = OnceLock::new();
    POLICY.get_or_init(|| RwLock::new(None))
}

pub fn set_active_policy(policy: SandboxPolicy) {
    let mode = policy.mode;
    if let Ok(mut g) = active_policy_store().write() {
        *g = Some(policy);
    }
    if let Ok(mut m) = sandbox_override().write() {
        *m = Some(mode);
    }
}

pub fn clear_active_policy() {
    if let Ok(mut g) = active_policy_store().write() {
        *g = None;
    }
}

pub fn active_policy() -> Option<SandboxPolicy> {
    active_policy_store().read().ok().and_then(|g| g.clone())
}

pub fn effective_policy(cwd: &Path) -> SandboxPolicy {
    if let Some(p) = active_policy() {
        return p;
    }
    let mode = current_sandbox_mode();
    let mut p = SandboxPolicy::locked_for_cwd(cwd);
    p.mode = mode;
    p.overlay_cwd = matches!(mode, SandboxMode::Strict);
    p
}

pub fn update_active_policy<F: FnOnce(&mut SandboxPolicy)>(cwd: &Path, f: F) -> SandboxPolicy {
    let mut g = active_policy_store()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut policy = g.clone().unwrap_or_else(|| {
        let mode = current_sandbox_mode();
        let mut p = SandboxPolicy::locked_for_cwd(cwd);
        p.mode = mode;
        p.overlay_cwd = matches!(mode, SandboxMode::Strict);
        p
    });
    f(&mut policy);
    let mode = policy.mode;
    *g = Some(policy.clone());
    drop(g);
    if let Ok(mut m) = sandbox_override().write() {
        *m = Some(mode);
    }
    policy
}

/// Secret directories/files hidden from sandboxed shell commands.
pub fn secret_paths_to_hide() -> Vec<PathBuf> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let candidates = [
        home.join(".ssh"),
        home.join(".aws"),
        home.join(".gnupg"),
        home.join(".netrc"),
        home.join(".config").join("kraut").join("key"),
        home.join(".kraut").join("key-index.json"),
    ];
    candidates.into_iter().filter(|p| p.exists()).collect()
}

/// Secret environment variable names scrubbed from sandboxed child commands.
pub fn secret_env_vars() -> Vec<String> {
    let mut names: Vec<String> = kraut_config::BUILTIN_PROVIDERS
        .iter()
        .flat_map(|p| p.env_vars.iter().copied())
        .map(str::to_string)
        .collect();
    names.push("BRAVE_API_KEY".into());
    names.push("KRAUT_X402_PAYMENT_HEADER".into());
    names.sort();
    names.dedup();
    names
}

pub fn detect_backend() -> SandboxBackend {
    if cfg!(target_os = "macos") {
        let p = PathBuf::from("/usr/bin/sandbox-exec");
        if p.is_file() {
            return SandboxBackend::MacosSeatbelt(p);
        }
    }
    if cfg!(target_os = "linux")
        && let Some(p) = find_in_path("bwrap")
    {
        return SandboxBackend::LinuxBwrap(p);
    }
    SandboxBackend::EnvScrubOnly
}

pub fn yama_ptrace_scope() -> Option<u32> {
    std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope")
        .ok()?
        .trim()
        .parse()
        .ok()
}

pub fn status() -> SandboxStatus {
    SandboxStatus {
        mode: current_sandbox_mode(),
        backend: detect_backend(),
        yama_ptrace_scope: yama_ptrace_scope(),
        hidden_paths: secret_paths_to_hide(),
        scrubbed_env_vars: secret_env_vars(),
    }
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(name);
        if full.is_file() {
            return Some(full);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

/// Overlay workspace paths for non-destructive writes without requiring a git worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayPaths {
    pub session_id: String,
    pub original_cwd: PathBuf,
    pub root_dir: PathBuf,
    pub upper_dir: PathBuf,
    pub work_dir: PathBuf,
    pub merged_dir: PathBuf,
    pub manifest_path: PathBuf,
    /// `true` when `merged_dir` is a copy-on-write clone (macOS APFS `cp -cR`) or full copy
    /// fallback; `false` when Linux `bwrap --overlay` mounts `upper_dir` over `original_cwd`.
    pub is_cow_clone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OverlayManifestEntry {
    size: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OverlayManifest {
    original_cwd: PathBuf,
    is_cow_clone: bool,
    entries: BTreeMap<String, OverlayManifestEntry>,
}

fn sanitize_session_id(session_id: &str) -> String {
    let cleaned: String = session_id
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

fn overlays_base_dir() -> PathBuf {
    kraut_config::Settings::kraut_home()
        .unwrap_or_else(|| std::env::temp_dir().join(".kraut"))
        .join("overlays")
}

/// Probe once whether `bwrap` supports `--overlay-src` / `--overlay`.
pub fn bwrap_supports_overlay(bwrap_exe: &Path) -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        std::process::Command::new(bwrap_exe)
            .arg("--help")
            .output()
            .map(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                let err = String::from_utf8_lossy(&o.stderr);
                out.contains("--overlay-src") || err.contains("--overlay-src")
            })
            .unwrap_or(false)
    })
}

fn should_skip_manifest_dir(name: &str) -> bool {
    matches!(name, "target" | "node_modules" | ".git")
}

fn collect_manifest(
    root: &Path,
    cur: &Path,
    out: &mut BTreeMap<String, OverlayManifestEntry>,
) -> Result<(), String> {
    if out.len() >= 200_000 {
        return Ok(());
    }
    let read_dir = std::fs::read_dir(cur)
        .map_err(|e| format!("failed to scan overlay dir {}: {e}", cur.display()))?;
    for entry in read_dir.flatten() {
        if out.len() >= 200_000 {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if should_skip_manifest_dir(&name) {
                continue;
            }
            collect_manifest(root, &path, out)?;
        } else if ft.is_file() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let dur = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .unwrap_or_default();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(
                rel,
                OverlayManifestEntry {
                    size: meta.len(),
                    mtime_secs: dur.as_secs(),
                    mtime_nanos: dur.subsec_nanos(),
                },
            );
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("failed to create dir {}: {e}", dst.display()))?;
    let read_dir =
        std::fs::read_dir(src).map_err(|e| format!("failed to read dir {}: {e}", src.display()))?;
    for entry in read_dir {
        let entry = entry.map_err(|e| format!("dir entry error in {}: {e}", src.display()))?;
        let name = entry.file_name();
        let from = entry.path();
        let to = dst.join(&name);
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type error for {}: {e}", from.display()))?;
        if ft.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ft.is_file() {
            std::fs::copy(&from, &to).map_err(|e| {
                format!("failed to copy {} -> {}: {e}", from.display(), to.display())
            })?;
            #[cfg(unix)]
            if let Ok(meta) = std::fs::metadata(&from) {
                let _ = std::fs::set_permissions(&to, meta.permissions());
            }
        } else if ft.is_symlink() {
            let Ok(target) = std::fs::read_link(&from) else {
                continue;
            };
            #[cfg(unix)]
            {
                let _ = std::os::unix::fs::symlink(&target, &to);
            }
            #[cfg(not(unix))]
            {
                let _ = target;
            }
        }
    }
    Ok(())
}

/// Prepare an isolated overlay workspace for `session_id` over `cwd` (no git worktree required).
///
/// - **macOS**: uses instant APFS copy-on-write cloning (`cp -cR`), falling back to recursive copy
///   on non-APFS or cross-volume targets.
/// - **Linux**: creates empty `upper`/`work` directories for `bwrap --overlay-src <cwd> --overlay`,
///   falling back to a copy inside `merged` when `bwrap` lacks `--overlay-src`.
/// - **Other OSes**: copies `cwd` into `merged` with a baseline manifest.
pub fn prepare_overlay(session_id: &str, cwd: &Path) -> Result<OverlayPaths, String> {
    let sanitized = sanitize_session_id(session_id);
    let root_dir = overlays_base_dir().join(&sanitized);
    let upper_dir = root_dir.join("upper");
    let work_dir = root_dir.join("work");
    let merged_dir = root_dir.join("merged");
    let manifest_path = root_dir.join("manifest.json");
    let canonical_cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());

    if manifest_path.is_file()
        && let Ok(text) = std::fs::read_to_string(&manifest_path)
        && let Ok(manifest) = serde_json::from_str::<OverlayManifest>(&text)
        && manifest.original_cwd == canonical_cwd
    {
        return Ok(OverlayPaths {
            session_id: sanitized,
            original_cwd: canonical_cwd,
            root_dir,
            upper_dir,
            work_dir,
            merged_dir,
            manifest_path,
            is_cow_clone: manifest.is_cow_clone,
        });
    }

    std::fs::create_dir_all(&upper_dir)
        .map_err(|e| format!("failed to create overlay upper dir: {e}"))?;
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("failed to create overlay work dir: {e}"))?;

    let use_linux_bwrap_overlay = cfg!(target_os = "linux")
        && matches!(detect_backend(), SandboxBackend::LinuxBwrap(ref exe) if bwrap_supports_overlay(exe));

    let (is_cow_clone, entries) = if use_linux_bwrap_overlay {
        std::fs::create_dir_all(&merged_dir)
            .map_err(|e| format!("failed to create overlay merged dir: {e}"))?;
        (false, BTreeMap::new())
    } else {
        if merged_dir.exists() {
            std::fs::remove_dir_all(&merged_dir).map_err(|e| {
                format!("failed to reset overlay dir {}: {e}", merged_dir.display())
            })?;
        }
        #[cfg(target_os = "macos")]
        {
            let cloned = std::process::Command::new("/bin/cp")
                .arg("-cR")
                .arg(&canonical_cwd)
                .arg(&merged_dir)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !cloned {
                if merged_dir.exists() {
                    let _ = std::fs::remove_dir_all(&merged_dir);
                }
                copy_dir_recursive(&canonical_cwd, &merged_dir)?;
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            copy_dir_recursive(&canonical_cwd, &merged_dir)?;
        }
        let mut map = BTreeMap::new();
        collect_manifest(&merged_dir, &merged_dir, &mut map)?;
        (true, map)
    };

    let manifest = OverlayManifest {
        original_cwd: canonical_cwd.clone(),
        is_cow_clone,
        entries,
    };
    let json = serde_json::to_string(&manifest)
        .map_err(|e| format!("failed to serialize overlay manifest: {e}"))?;
    std::fs::write(&manifest_path, json)
        .map_err(|e| format!("failed to write overlay manifest: {e}"))?;

    Ok(OverlayPaths {
        session_id: sanitized,
        original_cwd: canonical_cwd,
        root_dir,
        upper_dir,
        work_dir,
        merged_dir,
        manifest_path,
        is_cow_clone,
    })
}

fn collect_upper_files(root: &Path, cur: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let read_dir = std::fs::read_dir(cur)
        .map_err(|e| format!("failed to read overlay upper dir {}: {e}", cur.display()))?;
    for entry in read_dir.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if ft.is_char_device() {
                // Skip overlayfs whiteout markers.
                continue;
            }
        }
        if ft.is_dir() {
            if should_skip_manifest_dir(&name) {
                continue;
            }
            collect_upper_files(root, &path, out)?;
        } else if ft.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            out.push(rel);
        }
    }
    Ok(())
}

/// Return relative paths of files created or modified inside the overlay.
pub fn overlay_modified_files(overlay: &OverlayPaths) -> Result<Vec<PathBuf>, String> {
    if !overlay.is_cow_clone {
        let mut files = Vec::new();
        if overlay.upper_dir.is_dir() {
            collect_upper_files(&overlay.upper_dir, &overlay.upper_dir, &mut files)?;
        }
        files.sort();
        return Ok(files);
    }

    let text = std::fs::read_to_string(&overlay.manifest_path)
        .map_err(|e| format!("failed to read overlay manifest: {e}"))?;
    let manifest: OverlayManifest = serde_json::from_str(&text)
        .map_err(|e| format!("failed to parse overlay manifest: {e}"))?;
    let mut current = BTreeMap::new();
    collect_manifest(&overlay.merged_dir, &overlay.merged_dir, &mut current)?;

    let mut changed = Vec::new();
    for (rel, entry) in current {
        let is_changed = match manifest.entries.get(&rel) {
            None => true,
            Some(old) => {
                old.size != entry.size
                    || old.mtime_secs != entry.mtime_secs
                    || old.mtime_nanos != entry.mtime_nanos
            }
        };
        if is_changed {
            changed.push(PathBuf::from(rel));
        }
    }
    changed.sort();
    Ok(changed)
}

/// Copy added and modified files from `overlay` back into `overlay.original_cwd`.
pub fn overlay_apply(overlay: &OverlayPaths) -> Result<Vec<PathBuf>, String> {
    let modified = overlay_modified_files(overlay)?;
    let src_root = if overlay.is_cow_clone {
        &overlay.merged_dir
    } else {
        &overlay.upper_dir
    };
    let mut applied = Vec::new();
    for rel in modified {
        let src = src_root.join(&rel);
        let dst = overlay.original_cwd.join(&rel);
        if !src.is_file() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
        }
        std::fs::copy(&src, &dst).map_err(|e| {
            format!(
                "failed to apply {} -> {}: {e}",
                src.display(),
                dst.display()
            )
        })?;
        #[cfg(unix)]
        if let Ok(meta) = std::fs::metadata(&src) {
            let _ = std::fs::set_permissions(&dst, meta.permissions());
        }
        applied.push(rel);
    }
    if overlay.is_cow_clone {
        let mut entries = BTreeMap::new();
        collect_manifest(&overlay.merged_dir, &overlay.merged_dir, &mut entries)?;
        let manifest = OverlayManifest {
            original_cwd: overlay.original_cwd.clone(),
            is_cow_clone: true,
            entries,
        };
        if let Ok(json) = serde_json::to_string(&manifest) {
            let _ = std::fs::write(&overlay.manifest_path, json);
        }
    }
    Ok(applied)
}

/// Remove an overlay directory after verifying it resides under an `overlays` folder.
pub fn overlay_discard(overlay: &OverlayPaths) -> Result<(), String> {
    let in_overlays = overlay
        .root_dir
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "overlays");
    if !in_overlays {
        return Err(format!(
            "refusing to remove unexpected overlay path: {}",
            overlay.root_dir.display()
        ));
    }
    if overlay.root_dir.exists() {
        std::fs::remove_dir_all(&overlay.root_dir).map_err(|e| {
            format!(
                "failed to remove overlay {}: {e}",
                overlay.root_dir.display()
            )
        })?;
    }
    Ok(())
}

fn overlay_active_root(overlay: &OverlayPaths) -> &Path {
    if overlay.is_cow_clone {
        &overlay.merged_dir
    } else {
        &overlay.upper_dir
    }
}

fn validate_rel_overlay_path(rel: &Path) -> Result<PathBuf, String> {
    if rel.as_os_str().is_empty() {
        return Err("overlay relative path must not be empty".to_string());
    }
    if rel.is_absolute() {
        return Err(format!(
            "overlay path must be relative, not absolute: {}",
            rel.display()
        ));
    }
    let mut clean = PathBuf::new();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(part) => clean.push(part),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                return Err(format!(
                    "overlay path must not contain '..': {}",
                    rel.display()
                ));
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                return Err(format!("overlay path must be relative: {}", rel.display()));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("overlay relative path resolves to empty".to_string());
    }
    Ok(clean)
}

fn ensure_contained_in_root(root: &Path, candidate: &Path) -> Result<PathBuf, String> {
    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("failed to resolve overlay root {}: {e}", root.display()))?;
    if candidate.exists() || candidate.symlink_metadata().is_ok() {
        let canon = candidate.canonicalize().map_err(|e| {
            format!(
                "failed to resolve overlay path {}: {e}",
                candidate.display()
            )
        })?;
        if !canon.starts_with(&canon_root) {
            return Err(format!(
                "path escapes overlay root ({}): {}",
                canon_root.display(),
                candidate.display()
            ));
        }
        return Ok(canon);
    }

    let mut existing = candidate;
    let mut suffix = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            return Err(format!(
                "path escapes overlay root ({}): {}",
                canon_root.display(),
                candidate.display()
            ));
        };
        suffix.push(name.to_os_string());
        let Some(parent) = existing.parent() else {
            return Err(format!(
                "path escapes overlay root ({}): {}",
                canon_root.display(),
                candidate.display()
            ));
        };
        existing = parent;
    }
    let mut resolved = existing
        .canonicalize()
        .map_err(|e| format!("failed to resolve parent {}: {e}", existing.display()))?;
    if !resolved.starts_with(&canon_root) {
        return Err(format!(
            "path escapes overlay root ({}): {}",
            canon_root.display(),
            candidate.display()
        ));
    }
    for part in suffix.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

fn copy_file_preserve_perms(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    std::fs::copy(src, dst)
        .map_err(|e| format!("failed to copy {} -> {}: {e}", src.display(), dst.display()))?;
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(src) {
        let _ = std::fs::set_permissions(dst, meta.permissions());
    }
    Ok(())
}

fn copy_dir_safe(
    src_canon_root: &Path,
    src: &Path,
    dst: &Path,
    out_files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("failed to create dir {}: {e}", dst.display()))?;
    let read_dir =
        std::fs::read_dir(src).map_err(|e| format!("failed to read dir {}: {e}", src.display()))?;
    for entry in read_dir {
        let entry = entry.map_err(|e| format!("dir entry error in {}: {e}", src.display()))?;
        let from = entry.path();
        let ft = entry
            .file_type()
            .map_err(|e| format!("file_type error for {}: {e}", from.display()))?;
        if ft.is_symlink() {
            continue;
        }
        let canon_from = from
            .canonicalize()
            .map_err(|e| format!("failed to resolve {}: {e}", from.display()))?;
        if !canon_from.starts_with(src_canon_root) {
            continue;
        }
        let to = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_safe(src_canon_root, &canon_from, &to, out_files)?;
        } else if ft.is_file() {
            copy_file_preserve_perms(&canon_from, &to)?;
            out_files.push(to);
        }
    }
    Ok(())
}

/// Import a host file or directory into `overlay` (`merged_dir` for CoW clones, `upper_dir` for
/// Linux `bwrap` overlays).
///
/// Rejects `..` traversal, absolute destination paths, and symlink escapes outside the overlay
/// root. Returns the list of relative paths written inside the overlay.
pub fn overlay_import_path(
    overlay: &OverlayPaths,
    host_src: &Path,
    overlay_rel_dst: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    if !host_src.exists() {
        return Err(format!(
            "source path does not exist: {}",
            host_src.display()
        ));
    }
    let overlay_root = overlay_active_root(overlay);
    std::fs::create_dir_all(overlay_root).map_err(|e| {
        format!(
            "failed to create overlay dir {}: {e}",
            overlay_root.display()
        )
    })?;
    let canon_root = overlay_root.canonicalize().map_err(|e| {
        format!(
            "failed to resolve overlay root {}: {e}",
            overlay_root.display()
        )
    })?;

    let rel_dst = match overlay_rel_dst {
        Some(rel) => validate_rel_overlay_path(rel)?,
        None => {
            let name = host_src
                .file_name()
                .ok_or_else(|| format!("source path has no file name: {}", host_src.display()))?;
            validate_rel_overlay_path(Path::new(name))?
        }
    };
    let candidate = overlay_root.join(&rel_dst);
    let mut dst = ensure_contained_in_root(&canon_root, &candidate)?;

    if host_src.is_file() {
        if dst.is_dir() {
            let name = host_src
                .file_name()
                .ok_or_else(|| format!("source path has no file name: {}", host_src.display()))?;
            dst = ensure_contained_in_root(&canon_root, &dst.join(name))?;
        }
        copy_file_preserve_perms(host_src, &dst)?;
        let rel = dst.strip_prefix(&canon_root).unwrap_or(&dst).to_path_buf();
        return Ok(vec![rel]);
    }
    if host_src.is_dir() {
        if dst.is_file() {
            return Err(format!(
                "cannot import directory onto existing file in overlay: {}",
                rel_dst.display()
            ));
        }
        let canon_src = host_src
            .canonicalize()
            .map_err(|e| format!("failed to resolve source dir {}: {e}", host_src.display()))?;
        let mut written = Vec::new();
        copy_dir_safe(&canon_src, &canon_src, &dst, &mut written)?;
        let mut rels: Vec<PathBuf> = written
            .into_iter()
            .map(|p| p.strip_prefix(&canon_root).unwrap_or(&p).to_path_buf())
            .collect();
        rels.sort();
        return Ok(rels);
    }
    Err(format!(
        "unsupported source file type for overlay import: {}",
        host_src.display()
    ))
}

/// Export a file or directory from `overlay` (`merged_dir` for CoW clones, `upper_dir` for Linux
/// `bwrap` overlays) to `host_dst`.
///
/// Rejects `..` traversal, absolute overlay source paths, and symlink escapes outside the
/// overlay root. Returns the list of host destination paths written.
pub fn overlay_export_path(
    overlay: &OverlayPaths,
    overlay_rel_src: &Path,
    host_dst: &Path,
) -> Result<Vec<PathBuf>, String> {
    let overlay_root = overlay_active_root(overlay);
    if !overlay_root.is_dir() {
        return Err(format!(
            "overlay directory does not exist: {}",
            overlay_root.display()
        ));
    }
    let canon_root = overlay_root.canonicalize().map_err(|e| {
        format!(
            "failed to resolve overlay root {}: {e}",
            overlay_root.display()
        )
    })?;
    let rel_src = validate_rel_overlay_path(overlay_rel_src)?;
    let candidate = overlay_root.join(&rel_src);
    let src = ensure_contained_in_root(&canon_root, &candidate)?;
    if !src.exists() {
        return Err(format!(
            "path not found in overlay ({}): {}",
            overlay_root.display(),
            rel_src.display()
        ));
    }

    if src.is_file() {
        let final_dst = if host_dst.is_dir() {
            let name = rel_src
                .file_name()
                .ok_or_else(|| format!("overlay path has no file name: {}", rel_src.display()))?;
            host_dst.join(name)
        } else {
            host_dst.to_path_buf()
        };
        copy_file_preserve_perms(&src, &final_dst)?;
        return Ok(vec![final_dst]);
    }
    if src.is_dir() {
        if host_dst.is_file() {
            return Err(format!(
                "cannot export directory onto existing file: {}",
                host_dst.display()
            ));
        }
        let mut exported = Vec::new();
        copy_dir_safe(&canon_root, &src, host_dst, &mut exported)?;
        exported.sort();
        return Ok(exported);
    }
    Err(format!(
        "unsupported source file type in overlay: {}",
        rel_src.display()
    ))
}

fn escape_sbpl(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Build an Apple Seatbelt (SBPL) profile allowing reads/exec except secret paths,
/// and confining writes to `cwd` and `/tmp`.
pub fn build_seatbelt_profile(cwd: &Path, hidden: &[PathBuf]) -> String {
    let mut sb = String::new();
    sb.push_str("(version 1)\n");
    sb.push_str("(allow default)\n");
    sb.push_str("(deny file-write*)\n");
    sb.push_str(&format!(
        "(allow file-write* (subpath \"{}\") (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"/dev\"))\n",
        escape_sbpl(cwd)
    ));
    for h in hidden {
        let esc = escape_sbpl(h);
        if h.is_dir() {
            sb.push_str(&format!("(deny file-read* (subpath \"{esc}\"))\n"));
        } else {
            sb.push_str(&format!("(deny file-read* (literal \"{esc}\"))\n"));
        }
    }
    sb
}

/// Build a policy-aware Apple Seatbelt (SBPL) profile.
///
/// In `Strict` mode:
/// - Denies `network*` unless network access is enabled; when `proxy_addr` is `Some`, permits
///   outbound TCP strictly to `localhost:<proxy_port>` so traffic cannot bypass `azci::door::Door`.
/// - Denies reads outside `effective_cwd`, `policy.read_paths`, `policy.write_paths`, `extra_read`,
///   and standard system paths (keeping `file-read-metadata` allowed for `getcwd`/`realpath`).
/// - Confines writes strictly to `effective_write_root` (the overlay clone when active),
///   `policy.write_paths`, `/tmp`, `/private/tmp`, and `/dev`.
pub fn build_seatbelt_profile_with_policy(
    cwd: &Path,
    hidden: &[PathBuf],
    policy: &SandboxPolicy,
    proxy_addr: Option<SocketAddr>,
    overlay: Option<&OverlayPaths>,
    extra_read: &[PathBuf],
) -> String {
    let effective_cwd = match overlay {
        Some(ov) if ov.is_cow_clone => ov.merged_dir.as_path(),
        _ => cwd,
    };

    if policy.mode != SandboxMode::Strict {
        return build_seatbelt_profile(effective_cwd, hidden);
    }

    let mut sb = String::new();
    sb.push_str("(version 1)\n");
    sb.push_str("(allow default)\n");

    // Network policy
    sb.push_str("(deny network*)\n");
    if let Some(addr) = proxy_addr {
        sb.push_str(&format!(
            "(allow network-outbound (remote ip \"localhost:{}\"))\n",
            addr.port()
        ));
    } else if policy.network_read.is_open() || policy.network_write.is_open() {
        sb.push_str("(allow network-outbound)\n");
    }
    for port in &policy.open_ports {
        sb.push_str(&format!(
            "(allow network-inbound (local tcp \"localhost:{port}\"))\n"
        ));
        sb.push_str(&format!(
            "(allow network-bind (local tcp \"localhost:{port}\"))\n"
        ));
    }

    // Write policy
    sb.push_str("(deny file-write*)\n");
    sb.push_str(&format!(
        "(allow file-write* (subpath \"{}\") (subpath \"/tmp\") (subpath \"/private/tmp\") (subpath \"/dev\")",
        escape_sbpl(effective_cwd)
    ));
    for wp in &policy.write_paths {
        sb.push_str(&format!(" (subpath \"{}\")", escape_sbpl(wp)));
    }
    sb.push_str(")\n");

    // Read policy (strict allowlist + metadata for path traversal)
    sb.push_str("(deny file-read*)\n");
    sb.push_str("(allow file-read-metadata)\n");
    sb.push_str(&format!(
        "(allow file-read* (literal \"/\") (literal \"/Users\") (literal \"/Volumes\") (literal \"/var\") (literal \"/private\") (literal \"/private/var\") (subpath \"{}\") (subpath \"/usr\") (subpath \"/bin\") (subpath \"/sbin\") (subpath \"/lib\") (subpath \"/System\") (subpath \"/Library\") (subpath \"/opt/homebrew\") (subpath \"/etc\") (subpath \"/private/etc\") (subpath \"/private/var/tmp\") (subpath \"/private/var/db\") (subpath \"/private/var/select\") (subpath \"/private/tmp\") (subpath \"/dev\") (subpath \"/tmp\")",
        escape_sbpl(effective_cwd)
    ));
    for rp in policy
        .read_paths
        .iter()
        .chain(policy.write_paths.iter())
        .chain(extra_read.iter())
    {
        if rp.is_file() {
            sb.push_str(&format!(" (literal \"{}\")", escape_sbpl(rp)));
        } else {
            sb.push_str(&format!(" (subpath \"{}\")", escape_sbpl(rp)));
        }
    }
    if let Ok(tmpdir) = std::env::var("TMPDIR") {
        let p = Path::new(&tmpdir);
        if !tmpdir.is_empty() && p.exists() {
            sb.push_str(&format!(" (subpath \"{}\")", escape_sbpl(p)));
        }
    }
    sb.push_str(")\n");

    // Always apply secret-path denials last so they override any broader allow rule.
    for h in hidden {
        let esc = escape_sbpl(h);
        if h.is_dir() {
            sb.push_str(&format!("(deny file-read* (subpath \"{esc}\"))\n"));
        } else {
            sb.push_str(&format!("(deny file-read* (literal \"{esc}\"))\n"));
        }
    }
    sb
}

/// Reusable, backend-agnostic specification for both `tokio::process::Command` and `std::process::Command`.
#[derive(Debug, Clone)]
pub struct SandboxedCommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub clear_env: bool,
    pub env_set: Vec<(String, String)>,
    pub env_remove: Vec<String>,
}

impl SandboxedCommandSpec {
    pub fn to_tokio_command(&self) -> Command {
        let mut c = Command::new(&self.program);
        c.args(&self.args).current_dir(&self.cwd);
        if self.clear_env {
            c.env_clear();
        }
        for k in &self.env_remove {
            c.env_remove(k);
        }
        for (k, v) in &self.env_set {
            c.env(k, v);
        }
        c
    }

    pub fn to_std_command(&self) -> std::process::Command {
        let mut c = std::process::Command::new(&self.program);
        c.args(&self.args).current_dir(&self.cwd);
        if self.clear_env {
            c.env_clear();
        }
        for k in &self.env_remove {
            c.env_remove(k);
        }
        for (k, v) in &self.env_set {
            c.env(k, v);
        }
        c
    }
}

/// Returns a one-line warning when `backend` cannot fully enforce network or OS isolation for
/// `policy` (Linux `bwrap` with open network lacks netns/slirp filtering of raw sockets, and
/// `EnvScrubOnly` provides environment scrubbing only).
pub fn sandbox_network_caveat(policy: &SandboxPolicy, backend: &SandboxBackend) -> Option<String> {
    if policy.mode == SandboxMode::Off {
        return None;
    }
    match backend {
        SandboxBackend::LinuxBwrap(_) if policy.allows_network() => Some(
            "warning: bwrap shares the host network namespace when network access is open; raw sockets aren't blocked by HTTP proxy env vars without netns/slirp.".to_string(),
        ),
        SandboxBackend::EnvScrubOnly => Some(
            "warning: no OS sandbox backend found (EnvScrubOnly); only environment variable scrubbing is enforced.".to_string(),
        ),
        _ => None,
    }
}

/// Human-readable summary of enforced and advisory resource limits for `policy`.
///
/// Note: `ulimit -v` is intentionally NOT applied unconditionally on macOS (or to virtual-address-heavy
/// runtimes like Rust/Node/Go) because it breaks dynamic linking and address-space reservations.
/// Wall-clock timeout is always enforced by the runner via `SandboxPolicy::effective_timeout`.
pub fn format_shell_limits_note(policy: &SandboxPolicy) -> String {
    let mut parts = Vec::new();
    if let Some(secs) = policy.timeout_secs {
        parts.push(format!("timeout={secs}s"));
    }
    if let Some(mb) = policy.memory_limit_mb {
        parts.push(format!("mem={mb}MiB"));
    }
    if let Some(cpu) = policy.cpu_limit_pct {
        parts.push(format!("cpu={cpu}%"));
    }
    if parts.is_empty() {
        "unlimited".to_string()
    } else {
        parts.join(", ")
    }
}

fn wrap_shell_with_safe_rlimits(shell_cmd: &str, policy: &SandboxPolicy) -> String {
    if policy.mode != SandboxMode::Strict {
        return shell_cmd.to_string();
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut prefix = String::new();
    #[cfg(unix)]
    if let Some(secs) = policy.timeout_secs
        && secs > 0
    {
        // `ulimit -t` bounds CPU seconds on runaway loops; wall-clock timeout is enforced separately.
        prefix.push_str(&format!("ulimit -t {secs} 2>/dev/null || true; "));
    }
    #[cfg(target_os = "linux")]
    if std::env::var("KRAUT_SANDBOX_STRICT_RLIMIT").ok().as_deref() == Some("1")
        && let Some(mb) = policy.memory_limit_mb
        && mb >= 256
    {
        let kb = mb.saturating_mul(1024);
        prefix.push_str(&format!("ulimit -v {kb} 2>/dev/null || true; "));
    }
    if prefix.is_empty() {
        shell_cmd.to_string()
    } else {
        format!("{prefix}{shell_cmd}")
    }
}

fn extra_read_paths_from_proxy_env(proxy_env: &[(String, String)]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for (k, v) in proxy_env {
        if matches!(
            k.as_str(),
            "SSL_CERT_FILE" | "CURL_CA_BUNDLE" | "GIT_SSL_CAINFO" | "NODE_EXTRA_CA_CERTS"
        ) {
            let p = PathBuf::from(v);
            if p.exists() && !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    paths
}

/// Build a `SandboxedCommandSpec` enforcing `policy`, optional loopback proxy (`azci::door::Door`),
/// optional custom proxy env vars (e.g. `Proxy-Authorization` credentials + ephemeral CA cert path),
/// and optional `OverlayPaths`.
pub fn build_sandboxed_command_spec(
    shell_cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    proxy_addr: Option<SocketAddr>,
    proxy_env: &[(String, String)],
    overlay: Option<&OverlayPaths>,
) -> Result<SandboxedCommandSpec, String> {
    let backend = detect_backend();
    let hidden = secret_paths_to_hide();
    let scrub = secret_env_vars();
    let effective_cwd = match overlay {
        Some(ov) if ov.is_cow_clone => ov.merged_dir.clone(),
        _ => cwd.to_path_buf(),
    };
    let wrapped_cmd = wrap_shell_with_safe_rlimits(shell_cmd, policy);
    let extra_read = extra_read_paths_from_proxy_env(proxy_env);

    if policy.mode == SandboxMode::Off {
        return Ok(SandboxedCommandSpec {
            program: PathBuf::from("sh"),
            args: vec!["-c".into(), shell_cmd.to_string()],
            cwd: effective_cwd,
            clear_env: false,
            env_set: Vec::new(),
            env_remove: Vec::new(),
        });
    }

    if policy.mode == SandboxMode::Strict
        && matches!(backend, SandboxBackend::EnvScrubOnly)
        && std::env::var("KRAUT_ALLOW_UNSANDBOXED").ok().as_deref() != Some("1")
    {
        return Err(
            "Sandbox mode is 'strict' but no OS sandbox backend was found (need macOS sandbox-exec or Linux bwrap). Install bubblewrap, switch via `/sandbox auto`, or set KRAUT_ALLOW_UNSANDBOXED=1."
                .into(),
        );
    }

    let (program, args) = match &backend {
        SandboxBackend::MacosSeatbelt(exe) => {
            let profile = build_seatbelt_profile_with_policy(
                cwd,
                &hidden,
                policy,
                proxy_addr,
                overlay,
                &extra_read,
            );
            (
                exe.clone(),
                vec!["-p".into(), profile, "sh".into(), "-c".into(), wrapped_cmd],
            )
        }
        SandboxBackend::LinuxBwrap(exe) => {
            let mut a: Vec<String> = vec![
                "--ro-bind".into(),
                "/".into(),
                "/".into(),
                "--dev".into(),
                "/dev".into(),
                "--proc".into(),
                "/proc".into(),
            ];
            if policy.mode == SandboxMode::Strict {
                a.extend(["--tmpfs".into(), "/tmp".into()]);
            } else {
                a.extend(["--bind".into(), "/tmp".into(), "/tmp".into()]);
            }
            match overlay {
                Some(ov) if !ov.is_cow_clone && bwrap_supports_overlay(exe) => {
                    a.extend([
                        "--overlay-src".into(),
                        cwd.display().to_string(),
                        "--overlay".into(),
                        ov.upper_dir.display().to_string(),
                        ov.work_dir.display().to_string(),
                        cwd.display().to_string(),
                    ]);
                }
                Some(ov) if ov.is_cow_clone => {
                    let m = ov.merged_dir.display().to_string();
                    a.extend(["--bind".into(), m.clone(), m]);
                }
                _ => {
                    let c = cwd.display().to_string();
                    a.extend(["--bind".into(), c.clone(), c]);
                }
            }
            for wp in &policy.write_paths {
                if wp.exists() {
                    let s = wp.display().to_string();
                    a.extend(["--bind".into(), s.clone(), s]);
                }
            }
            for rp in policy.read_paths.iter().chain(extra_read.iter()) {
                if rp.exists() {
                    let s = rp.display().to_string();
                    a.extend(["--ro-bind".into(), s.clone(), s]);
                }
            }
            // Note: on Linux bwrap without slirp/netns socket forwarding, `--unshare-net` prevents
            // reaching a host `127.0.0.1:<proxy_port>` proxy. We keep full kernel `--unshare-net`
            // whenever the policy denies all network access.
            if policy.mode == SandboxMode::Strict && !policy.allows_network() {
                a.push("--unshare-net".into());
            }
            a.extend([
                "--unshare-pid".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--die-with-parent".into(),
                "--new-session".into(),
            ]);
            for h in &hidden {
                if h.is_dir() {
                    a.extend(["--tmpfs".into(), h.display().to_string()]);
                } else {
                    a.extend([
                        "--ro-bind".into(),
                        "/dev/null".into(),
                        h.display().to_string(),
                    ]);
                }
            }
            a.extend([
                "--chdir".into(),
                effective_cwd.display().to_string(),
                "sh".into(),
                "-c".into(),
                wrapped_cmd,
            ]);
            (exe.clone(), a)
        }
        SandboxBackend::EnvScrubOnly => (PathBuf::from("sh"), vec!["-c".into(), wrapped_cmd]),
    };

    let (clear_env, mut env_set, env_remove) = if policy.mode == SandboxMode::Strict {
        let mut allowed = Vec::new();
        for key in &policy.allowed_env {
            if let Ok(val) = std::env::var(key) {
                allowed.push((key.clone(), val));
            }
        }
        (true, allowed, Vec::new())
    } else {
        (false, Vec::new(), scrub)
    };

    if !proxy_env.is_empty() {
        for (k, v) in proxy_env {
            env_set.retain(|(ek, _)| ek != k);
            env_set.push((k.clone(), v.clone()));
        }
    } else if let Some(addr) = proxy_addr {
        let url = format!("http://{addr}");
        for k in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            env_set.retain(|(ek, _)| ek != k);
            env_set.push((k.to_string(), url.clone()));
        }
        for k in ["NO_PROXY", "no_proxy"] {
            env_set.retain(|(ek, _)| ek != k);
            env_set.push((k.to_string(), String::new()));
        }
    }

    let cache_val = policy.cache_url.as_deref().unwrap_or("off");
    env_set.retain(|(ek, _)| ek != "AZCI_CACHE_REMOTE");
    env_set.push(("AZCI_CACHE_REMOTE".to_string(), cache_val.to_string()));

    Ok(SandboxedCommandSpec {
        program,
        args,
        cwd: effective_cwd,
        clear_env,
        env_set,
        env_remove,
    })
}

/// Build a sandboxed `tokio::process::Command` using an explicit `SandboxPolicy`, optional proxy,
/// and optional overlay workspace.
pub fn build_sandboxed_shell_with_policy(
    shell_cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    proxy_addr: Option<SocketAddr>,
    overlay: Option<&OverlayPaths>,
) -> Result<Command, String> {
    Ok(
        build_sandboxed_command_spec(shell_cmd, cwd, policy, proxy_addr, &[], overlay)?
            .to_tokio_command(),
    )
}

/// Build a sandboxed `tokio::process::Command` with explicit proxy environment variables
/// (such as `azci::door::Door`'s `Proxy-Authorization` URL and ephemeral CA cert path).
pub fn build_sandboxed_shell_with_proxy_env(
    shell_cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    proxy_addr: Option<SocketAddr>,
    proxy_env: &[(String, String)],
    overlay: Option<&OverlayPaths>,
) -> Result<Command, String> {
    Ok(
        build_sandboxed_command_spec(shell_cmd, cwd, policy, proxy_addr, proxy_env, overlay)?
            .to_tokio_command(),
    )
}

/// Build a sandboxed `std::process::Command` with explicit proxy env vars (used by `/run`).
pub fn build_sandboxed_std_shell_with_policy(
    shell_cmd: &str,
    cwd: &Path,
    policy: &SandboxPolicy,
    proxy_addr: Option<SocketAddr>,
    proxy_env: &[(String, String)],
    overlay: Option<&OverlayPaths>,
) -> Result<std::process::Command, String> {
    Ok(
        build_sandboxed_command_spec(shell_cmd, cwd, policy, proxy_addr, proxy_env, overlay)?
            .to_std_command(),
    )
}

/// Build a sandboxed `tokio::process::Command` for running `sh -c <shell_cmd>` inside `cwd`.
///
/// Preserves existing behavior when no `active_policy()` is installed; delegates to
/// `build_sandboxed_shell_with_policy` when an active policy is set.
pub fn build_sandboxed_shell(shell_cmd: &str, cwd: &Path) -> Result<Command, String> {
    if let Some(policy) = active_policy() {
        return build_sandboxed_shell_with_policy(shell_cmd, cwd, &policy, None, None);
    }
    let policy = effective_policy(cwd);
    build_sandboxed_shell_with_policy(shell_cmd, cwd, &policy, None, None)
}

fn push_unique_need(out: &mut Vec<(AccessNeedKind, String)>, kind: AccessNeedKind, target: String) {
    let norm = normalize_need_target(kind, &target);
    if !norm.is_empty() && !out.iter().any(|(k, t)| *k == kind && *t == norm) {
        out.push((kind, norm));
    }
}

fn is_local_cargo_subcommand(args: &[String]) -> bool {
    let has_offline = args.iter().any(|a| a == "--offline" || a == "--frozen");
    if has_offline {
        return true;
    }
    let sub = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str);
    matches!(
        sub,
        Some(
            "check" | "build" | "test" | "fmt" | "clippy" | "doc" | "metadata" | "bench" | "clean"
        )
    )
}

/// Static pre-scan of a shell command using `azci::shell::commands` and `azci::door_reach::hosts_of`
/// (plus supplemental `http://` URLs and `$VAR` / `${VAR}` references).
///
/// Pure function: does not mutate `DetectedNeedsQueue` so callers/tests decide whether to record.
pub fn prescan_shell_command(cmd: &str, policy: &SandboxPolicy) -> Vec<(AccessNeedKind, String)> {
    let mut needs = Vec::new();
    let mut inline_assigned = HashSet::new();

    // 1. Reuse azci's shell parser + door_reach host extractor.
    let parsed = azci::shell::commands(cmd, azci::shell::Shell::Bash);
    for command in &parsed {
        for assignment in &command.env {
            if let Some((k, _)) = assignment.split_once('=') {
                inline_assigned.insert(k.trim().to_string());
            }
        }
        let prog_base = Path::new(&command.program)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&command.program);
        let skip_registry = prog_base == "cargo" && is_local_cargo_subcommand(&command.args);
        if !skip_registry && let Some(hosts) = azci::door_reach::hosts_of(command) {
            for host in hosts {
                if !host.is_empty() && !policy.network_read.allows_host(&host) {
                    push_unique_need(&mut needs, AccessNeedKind::NetRead, host);
                }
            }
        }
    }

    // 2. Catch plain `http://` URLs (azci::door_reach intentionally focuses on https://).
    static HTTP_RE: OnceLock<Option<Regex>> = OnceLock::new();
    if let Some(re) = HTTP_RE
        .get_or_init(|| Regex::new(r#"https?://([^\s/"'?#<>]+)"#).ok())
        .as_ref()
    {
        for cap in re.captures_iter(cmd) {
            if let Some(m) = cap.get(1)
                && let Some(host) = azci::door_reach::host_of_authority(m.as_str())
                && !policy.network_read.allows_host(&host)
            {
                push_unique_need(&mut needs, AccessNeedKind::NetRead, host);
            }
        }
    }

    // 3. Extract `$VAR` / `${VAR}` references outside single quotes.
    let mut unquoted = String::with_capacity(cmd.len());
    let mut in_single = false;
    let mut prev_backslash = false;
    for ch in cmd.chars() {
        if prev_backslash {
            prev_backslash = false;
            unquoted.push(ch);
            continue;
        }
        if ch == '\\' && !in_single {
            prev_backslash = true;
            unquoted.push(ch);
            continue;
        }
        if ch == '\'' {
            in_single = !in_single;
            continue;
        }
        if !in_single {
            unquoted.push(ch);
        }
    }

    static VAR_RE: OnceLock<Option<Regex>> = OnceLock::new();
    if let Some(re) = VAR_RE
        .get_or_init(|| Regex::new(r"\$\{?([A-Z_][A-Z0-9_]*)\}?").ok())
        .as_ref()
    {
        for cap in re.captures_iter(&unquoted) {
            if let Some(m) = cap.get(1) {
                let name = m.as_str();
                if !inline_assigned.contains(name)
                    && !policy.allowed_env.iter().any(|allowed| allowed == name)
                {
                    push_unique_need(&mut needs, AccessNeedKind::EnvVar, name.to_string());
                }
            }
        }
    }

    needs
}

fn extract_candidate_path(line: &str) -> Option<String> {
    for raw in line.split_whitespace() {
        let tok = raw.trim_matches(|c: char| {
            matches!(
                c,
                '\'' | '"' | ':' | ',' | ';' | '(' | ')' | '[' | ']' | '`'
            )
        });
        if tok.len() >= 2
            && (tok.starts_with('/') || tok.starts_with("~/") || tok.starts_with("./"))
            && !tok.starts_with("//")
        {
            return Some(tok.to_string());
        }
    }
    None
}

fn extract_candidate_host(line: &str) -> Option<String> {
    static URL_HOST_RE: OnceLock<Option<Regex>> = OnceLock::new();
    if let Some(re) = URL_HOST_RE
        .get_or_init(|| Regex::new(r#"https?://([^\s/"'?#<>]+)"#).ok())
        .as_ref()
        && let Some(cap) = re.captures(line)
        && let Some(m) = cap.get(1)
        && let Some(host) = azci::door_reach::host_of_authority(m.as_str())
    {
        return Some(host);
    }
    if let Some(pos) = line.to_ascii_lowercase().find("resolve host") {
        let rest = &line[pos + "resolve host".len()..];
        let tok = rest
            .trim_start_matches(|c: char| c == ':' || c.is_whitespace())
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c: char| matches!(c, '\'' | '"' | '.' | ',' | ';'));
        if let Some(host) = normalize_host(tok)
            && host.contains('.')
        {
            return Some(host);
        }
    }
    None
}

/// Scan command stderr for OS sandbox / network denials and record them into `DetectedNeedsQueue`.
pub fn scan_stderr_for_denials(stderr: &str, source: &str) -> Vec<AccessNeed> {
    let mut recorded = Vec::new();
    for line in stderr.lines() {
        let lower = line.to_ascii_lowercase();
        let is_net_denial = lower.contains("could not resolve host")
            || lower.contains("temporary failure in name resolution")
            || lower.contains("network is unreachable")
            || lower.contains("failed to connect to")
            || lower.contains("azci: this host is not open")
            || lower.contains("is not open for this job");
        let is_fs_denial = lower.contains("operation not permitted")
            || lower.contains("permission denied")
            || lower.contains("eacces")
            || lower.contains("eperm")
            || lower.contains("read-only file system")
            || lower.contains("erofs");

        if is_net_denial {
            if let Some(host) = extract_candidate_host(line) {
                recorded.push(record_access_need(AccessNeedKind::NetRead, &host, source));
            }
            continue;
        }
        if is_fs_denial && let Some(path) = extract_candidate_path(line) {
            let is_write = lower.contains("read-only file system")
                || lower.contains("erofs")
                || lower.contains("create")
                || lower.contains("write")
                || lower.contains("mkdir")
                || lower.contains("touch")
                || lower.contains("unlink")
                || lower.contains("remove");
            let kind = if is_write {
                AccessNeedKind::PathWrite
            } else {
                AccessNeedKind::PathRead
            };
            recorded.push(record_access_need(kind, &path, source));
        }
    }
    recorded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seatbelt_profile_restricts_writes_and_hides_secret_paths() {
        let cwd = PathBuf::from("/Users/demo/project");
        let hidden = vec![
            PathBuf::from("/Users/demo/.ssh"),
            PathBuf::from("/Users/demo/.netrc"),
        ];
        let mut prof = build_seatbelt_profile(&cwd, &hidden);
        assert!(prof.contains("(deny file-write*)"));
        assert!(prof.contains("(subpath \"/Users/demo/project\")"));
        assert!(prof.contains("(deny file-read*"));
        assert!(prof.contains("/Users/demo/.ssh"));
        assert!(prof.contains("/Users/demo/.netrc"));
        prof.clear();
    }

    #[test]
    fn strict_seatbelt_denies_network_except_proxy_port() {
        let cwd = PathBuf::from("/Users/demo/project");
        let hidden = vec![PathBuf::from("/Users/demo/.ssh")];
        let mut policy = SandboxPolicy::locked_for_cwd(&cwd);
        policy.open_ports.push(3000);
        let addr: SocketAddr = "127.0.0.1:41234".parse().expect("valid addr");
        let prof =
            build_seatbelt_profile_with_policy(&cwd, &hidden, &policy, Some(addr), None, &[]);
        assert!(prof.contains("(deny network*)"));
        assert!(prof.contains("(allow network-outbound (remote ip \"localhost:41234\"))"));
        assert!(prof.contains("(allow network-inbound (local tcp \"localhost:3000\"))"));
        assert!(prof.contains("(deny file-read*)"));
        assert!(prof.contains("(allow file-read-metadata)"));
    }

    #[test]
    fn sandbox_mode_parses_and_secret_env_list_covers_keys() {
        assert_eq!("off".parse::<SandboxMode>().unwrap(), SandboxMode::Off);
        assert_eq!("auto".parse::<SandboxMode>().unwrap(), SandboxMode::Auto);
        assert_eq!(
            "strict".parse::<SandboxMode>().unwrap(),
            SandboxMode::Strict
        );
        assert!("bogus".parse::<SandboxMode>().is_err());

        let envs = secret_env_vars();
        assert!(envs.iter().any(|e| e == "ANTHROPIC_API_KEY"));
        assert!(envs.iter().any(|e| e == "BRAVE_API_KEY"));
        assert!(envs.iter().any(|e| e == "KRAUT_X402_PAYMENT_HEADER"));
    }

    #[test]
    fn network_access_matches_exact_wildcard_and_blocks_private_for_any_public() {
        let allow = NetworkAccess::Allowlist(vec!["crates.io".into(), "*.github.com".into()]);
        assert!(allow.allows_host("crates.io"));
        assert!(allow.allows_host("CRATES.IO:443"));
        assert!(!allow.allows_host("index.crates.io"));
        assert!(allow.allows_host("api.github.com"));
        assert!(allow.allows_host("github.com"));
        assert!(!allow.allows_host("evil-github.com"));

        let pub_only = NetworkAccess::AnyPublic;
        assert!(pub_only.allows_host("example.com"));
        assert!(!pub_only.allows_host("localhost"));
        assert!(!pub_only.allows_host("127.0.0.1"));
        assert!(!pub_only.allows_host("169.254.169.254"));
        assert!(!pub_only.allows_host("192.168.1.5"));
        assert!(!pub_only.allows_host("10.0.0.1"));
    }

    #[test]
    fn prescan_detects_urls_and_env_vars_while_ignoring_single_quotes() {
        let cwd = PathBuf::from("/tmp/demo");
        let policy = SandboxPolicy::locked_for_cwd(&cwd);
        let needs = prescan_shell_command(
            "curl https://api.example.com/v1 && echo $MY_TOKEN '$SKIP_ME' && cargo check --offline",
            &policy,
        );
        assert!(needs.contains(&(AccessNeedKind::NetRead, "api.example.com".into())));
        assert!(needs.contains(&(AccessNeedKind::EnvVar, "MY_TOKEN".into())));
        assert!(!needs.iter().any(|(_, t)| t == "SKIP_ME"));
        assert!(!needs.iter().any(|(_, t)| t == "index.crates.io"));
    }

    #[test]
    fn policy_allow_need_updates_all_kinds() {
        let mut p = SandboxPolicy::locked_for_cwd(Path::new("/tmp"));
        p.allow_need(AccessNeedKind::PathRead, "/opt/data");
        p.allow_need(AccessNeedKind::PathWrite, "/tmp/out");
        p.allow_need(AccessNeedKind::EnvVar, "$CUSTOM_FLAG");
        p.allow_need(AccessNeedKind::NetRead, "docs.rs");
        p.allow_need(AccessNeedKind::NetWrite, "api.example.com");
        p.allow_need(AccessNeedKind::Port, "localhost:8080");
        assert!(p.read_paths.contains(&PathBuf::from("/opt/data")));
        assert!(p.write_paths.contains(&PathBuf::from("/tmp/out")));
        assert!(p.allowed_env.contains(&"CUSTOM_FLAG".to_string()));
        assert!(p.network_read.allows_host("docs.rs"));
        assert!(p.network_write.allows_host("api.example.com"));
        assert!(p.open_ports.contains(&8080));
    }

    #[test]
    fn secrets_cache_and_wasm_labels_and_settings_roundtrip() {
        let cwd = Path::new("/tmp");
        let locked = SandboxPolicy::locked_for_cwd(cwd);
        assert_eq!(locked.secrets_store, None);
        assert!(locked.secrets_read_only);
        assert_eq!(locked.cache_url.as_deref(), Some(DEFAULT_CACHE_URL));
        assert_eq!(locked.secrets_label(), "off");
        assert_eq!(locked.cache_label(), "cache.azlin.io");
        assert_eq!(locked.wasm_sandbox_label(), "on");

        let mut custom = locked;
        custom.mode = SandboxMode::Auto;
        custom.secrets_store = Some("azlin".into());
        custom.secrets_read_only = false;
        custom.cache_url = Some("http://localhost:9000/".into());
        assert_eq!(custom.secrets_label(), "rw:azlin");
        assert_eq!(custom.cache_label(), "localhost:9000");
        assert_eq!(custom.wasm_sandbox_label(), "auto");

        let mut off_settings = custom.to_settings();
        off_settings.mode = Some("off".into());
        off_settings.secrets_store = Some("none".into());
        off_settings.secrets_read_only = Some(true);
        off_settings.cache_url = Some("off".into());
        let restored = SandboxPolicy::from_settings(&off_settings, cwd);
        assert_eq!(restored.secrets_store, None);
        assert!(restored.secrets_read_only);
        assert_eq!(restored.cache_url, None);
        assert_eq!(restored.secrets_label(), "off");
        assert_eq!(restored.cache_label(), "off");
        assert_eq!(restored.wasm_sandbox_label(), "off");

        let empty_url = SandboxSettings {
            cache_url: Some("   ".into()),
            ..Default::default()
        };
        assert_eq!(
            SandboxPolicy::from_settings(&empty_url, cwd).cache_url,
            None
        );

        let default_url = SandboxPolicy::from_settings(&SandboxSettings::default(), cwd);
        assert_eq!(default_url.cache_url.as_deref(), Some(DEFAULT_CACHE_URL));
    }

    #[test]
    fn overlay_import_and_export_roundtrip_and_traversal_rejection() {
        let base = std::env::temp_dir().join(format!("kraut-ov-io-{}", uuid::Uuid::new_v4()));
        let host_in = base.join("in");
        let host_out = base.join("out");
        let root_dir = base.join("overlays").join("sess1");
        let merged_dir = root_dir.join("merged");
        let upper_dir = root_dir.join("upper");
        let work_dir = root_dir.join("work");
        std::fs::create_dir_all(host_in.join("dir/sub")).unwrap();
        std::fs::create_dir_all(&merged_dir).unwrap();
        std::fs::create_dir_all(&upper_dir).unwrap();
        std::fs::create_dir_all(&work_dir).unwrap();
        let src_file = host_in.join("hello.txt");
        std::fs::write(&src_file, "hello overlay").unwrap();
        std::fs::write(host_in.join("dir/sub/nested.txt"), "nested data").unwrap();

        let cow_ov = OverlayPaths {
            session_id: "sess1".into(),
            original_cwd: base.join("orig"),
            root_dir: root_dir.clone(),
            upper_dir: upper_dir.clone(),
            work_dir: work_dir.clone(),
            merged_dir: merged_dir.clone(),
            manifest_path: root_dir.join("manifest.json"),
            is_cow_clone: true,
        };

        let imported_file = overlay_import_path(&cow_ov, &src_file, None).expect("import file");
        assert_eq!(imported_file, vec![PathBuf::from("hello.txt")]);
        assert_eq!(
            std::fs::read_to_string(merged_dir.join("hello.txt")).unwrap(),
            "hello overlay"
        );

        let imported_dir =
            overlay_import_path(&cow_ov, &host_in.join("dir"), Some(Path::new("copied")))
                .expect("import dir");
        assert_eq!(imported_dir, vec![PathBuf::from("copied/sub/nested.txt")]);

        let exported_file = overlay_export_path(
            &cow_ov,
            Path::new("hello.txt"),
            &host_out.join("hello-copy.txt"),
        )
        .expect("export file");
        assert_eq!(exported_file, vec![host_out.join("hello-copy.txt")]);
        assert_eq!(
            std::fs::read_to_string(host_out.join("hello-copy.txt")).unwrap(),
            "hello overlay"
        );

        let exported_dir =
            overlay_export_path(&cow_ov, Path::new("copied"), &host_out.join("copied-out"))
                .expect("export dir");
        assert_eq!(
            exported_dir,
            vec![host_out.join("copied-out/sub/nested.txt")]
        );

        assert!(overlay_import_path(&cow_ov, &src_file, Some(Path::new("../escape.txt"))).is_err());
        assert!(overlay_import_path(&cow_ov, &src_file, Some(Path::new("/abs.txt"))).is_err());
        assert!(overlay_export_path(&cow_ov, Path::new("../secret"), &host_out).is_err());
        assert!(overlay_export_path(&cow_ov, Path::new("/etc/hosts"), &host_out).is_err());

        let bwrap_ov = OverlayPaths {
            is_cow_clone: false,
            ..cow_ov
        };
        let bwrap_imp = overlay_import_path(&bwrap_ov, &src_file, Some(Path::new("bwrap.txt")))
            .expect("bwrap import");
        assert_eq!(bwrap_imp, vec![PathBuf::from("bwrap.txt")]);
        assert!(upper_dir.join("bwrap.txt").is_file());
        let bwrap_exp = overlay_export_path(
            &bwrap_ov,
            Path::new("bwrap.txt"),
            &host_out.join("bwrap-out.txt"),
        )
        .expect("bwrap export");
        assert_eq!(bwrap_exp, vec![host_out.join("bwrap-out.txt")]);

        let _ = std::fs::remove_dir_all(&base);
    }
}
