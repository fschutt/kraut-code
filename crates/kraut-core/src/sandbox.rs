//! Pure-safe OS sandboxing for shell commands (`Bash` tool), inspired by `../azul/libs/azci`.
//!
//! Because Kraut Code enforces `#![forbid(unsafe_code)]`, this module uses OS-native
//! unprivileged sandbox wrappers instead of raw `libc::syscall`:
//! - **macOS**: `sandbox-exec` (Seatbelt SBPL profile) — blocks writes outside `cwd` + `/tmp`
//!   and blocks reads of sensitive secret paths (`~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.kraut/key-index.json`,
//!   `~/.config/kraut/key`, `~/.netrc`).
//! - **Linux**: `bwrap` (Bubblewrap) when installed — read-only root, writable `cwd` + `/tmp`,
//!   masked secret directories via `--tmpfs`, `--unshare-pid`, `--die-with-parent`, `--new-session`.
//! - **All OSes**: strips sensitive provider API key env vars before spawning sandboxed commands.
//! - Also probes `/proc/sys/kernel/yama/ptrace_scope` (matching `azci/src/landlock.rs` diagnostics).

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use tokio::process::Command;

/// Sandbox enforcement level for the `Bash` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SandboxMode {
    /// Disable OS sandbox wrapper (legacy unsandboxed shell).
    Off,
    /// Scrub sensitive env vars and apply OS sandbox (Seatbelt / Bubblewrap) when available.
    #[default]
    Auto,
    /// Refuse to execute `Bash` if no OS sandbox backend (`sandbox-exec` / `bwrap`) is available.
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

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(name);
        if full.is_file() {
            return Some(full);
        }
    }
    None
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

/// Build a sandboxed `tokio::process::Command` for running `sh -c <shell_cmd>` inside `cwd`.
pub fn build_sandboxed_shell(shell_cmd: &str, cwd: &Path) -> Result<Command, String> {
    let mode = current_sandbox_mode();
    let backend = detect_backend();
    let hidden = secret_paths_to_hide();
    let scrub = secret_env_vars();

    let mut cmd = match (mode, &backend) {
        (SandboxMode::Off, _) => {
            let mut c = Command::new("sh");
            c.arg("-c").arg(shell_cmd).current_dir(cwd);
            return Ok(c);
        }
        (SandboxMode::Strict, SandboxBackend::EnvScrubOnly) => {
            return Err(
                "Sandbox mode is 'strict' but no OS sandbox backend was found (need macOS sandbox-exec or Linux bwrap). Install bubblewrap or switch via `/sandbox auto`."
                    .into(),
            );
        }
        (_, SandboxBackend::MacosSeatbelt(exe)) => {
            let profile = build_seatbelt_profile(cwd, &hidden);
            let mut c = Command::new(exe);
            c.arg("-p")
                .arg(profile)
                .arg("sh")
                .arg("-c")
                .arg(shell_cmd)
                .current_dir(cwd);
            c
        }
        (_, SandboxBackend::LinuxBwrap(exe)) => {
            let mut c = Command::new(exe);
            c.arg("--ro-bind")
                .arg("/")
                .arg("/")
                .arg("--dev")
                .arg("/dev")
                .arg("--proc")
                .arg("/proc")
                .arg("--bind")
                .arg(cwd)
                .arg(cwd)
                .arg("--bind")
                .arg("/tmp")
                .arg("/tmp")
                .arg("--unshare-pid")
                .arg("--cap-drop")
                .arg("ALL")
                .arg("--die-with-parent")
                .arg("--new-session");
            for h in &hidden {
                if h.is_dir() {
                    c.arg("--tmpfs").arg(h);
                } else {
                    c.arg("--ro-bind").arg("/dev/null").arg(h);
                }
            }
            c.arg("--chdir").arg(cwd).arg("sh").arg("-c").arg(shell_cmd);
            c
        }
        (SandboxMode::Auto, SandboxBackend::EnvScrubOnly) => {
            let mut c = Command::new("sh");
            c.arg("-c").arg(shell_cmd).current_dir(cwd);
            c
        }
    };

    for var in scrub {
        cmd.env_remove(var);
    }
    Ok(cmd)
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
        // Build profile using a helper check on directory vs file syntax.
        let mut prof = build_seatbelt_profile(&cwd, &hidden);
        assert!(prof.contains("(deny file-write*)"));
        assert!(prof.contains("(subpath \"/Users/demo/project\")"));
        assert!(prof.contains("(deny file-read*"));
        assert!(prof.contains("/Users/demo/.ssh"));
        assert!(prof.contains("/Users/demo/.netrc"));
        prof.clear();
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
}
