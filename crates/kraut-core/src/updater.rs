//! Signed auto-updater for Kraut Code mirroring Azul's release verification chain.
//!
//! Security posture:
//! 1. **Install-kind guard (`InstallKind`)**: refuses to self-update binaries owned by system
//!    package managers (`/usr`, dpkg/rpm, Snap, Flatpak, WindowsApps) or non-writable paths.
//! 2. **Two-tier minisign chain (Azul-compatible)**:
//!    - Compiled-in root public key(s) (`ROOT_PUBLIC_KEYS`) verify `signing_key_statement_sig`
//!      over `azul-signing-key-v1|pubkey=<b64>|expires=<unix>|generation=<n>`.
//!    - The appointed signing key verifies the artifact bytes (streamed once alongside SHA-256)
//!      and verifies `release_statement_sig` over
//!      `azul-release-v1|app=<id>|version=<semver>|platform=<os-arch>|sha256=<hex>|released=<unix>|min_generation=<n>`.
//! 3. **Monotonic anti-rollback (`UpdateState`)**: `highest_version`, `key_generation`, and
//!    `clock_floor_unix` only advance after a complete chain verifies.
//! 4. **Safe staging & atomic swap**: extracts into `~/.kraut/staging/`, saves `<exe>.prev` for
//!    one-step rollback (`kraut update --rollback`), and atomically replaces the target binary.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256, Sha384};
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Compiled-in Base64 minisign **root** public key(s) for Kraut Code official releases.
/// Populate after running `scripts/sign-release.sh init-root` offline.
/// While empty, `kraut update` warns loudly and refuses automatic installs without
/// explicit `--allow-unsigned` (matching Azul's fail-closed posture).
pub const ROOT_PUBLIC_KEYS: &[&str] = &[];

/// Default GitHub repository hosting Kraut Code releases.
pub const DEFAULT_REPO: &str = "fschutt/kraut-code";

/// Default app identifier embedded in signed `azul-release-v1` statements.
pub const APP_ID: &str = "kraut";

/// Background check cooldown (24 hours, matching Claude Code / desktop updaters).
pub const CHECK_COOLDOWN_SECS: u64 = 24 * 60 * 60;

/// Maximum allowed clock skew for `released=` timestamps in signed release statements.
const MAX_FUTURE_SKEW_SECS: u64 = 300;

/// Maximum bytes allowed when reading a release manifest JSON file.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Maximum uncompressed binary size allowed during extraction (512 MiB).
const MAX_BINARY_BYTES: u64 = 512 * 1024 * 1024;

/// Describes how the running executable was installed so self-update never fights package managers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    /// Owned by a system package manager (under `/usr`, Homebrew Cellar, dpkg/rpm).
    SystemPackageManager,
    /// Running inside Snap confinement (`$SNAP` is set).
    Snap,
    /// Running inside a Flatpak sandbox (`/.flatpak-info` exists).
    Flatpak,
    /// Installed via Microsoft Store (`WindowsApps`).
    WindowsStore,
    /// User-writable install (e.g. `~/.local/bin`, `%LOCALAPPDATA%`, dev target dir).
    UserWritable,
    /// Manual install in a directory not writable by the current user.
    ReadOnly,
}

impl InstallKind {
    /// Detects the install kind of the currently running executable.
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        Self::detect_for(&exe, std::env::var_os("SNAP").is_some())
    }

    /// Parameterized detection for unit tests.
    pub fn detect_for(exe: &Path, snap_env: bool) -> Self {
        if snap_env {
            return Self::Snap;
        }
        if Path::new("/.flatpak-info").exists() {
            return Self::Flatpak;
        }
        let s = exe
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if s.contains("/windowsapps/") {
            return Self::WindowsStore;
        }
        if s.starts_with("/usr/")
            || s.starts_with("/opt/homebrew/")
            || s.contains("/homebrew/cellar/")
            || s.contains("/nix/store/")
        {
            return Self::SystemPackageManager;
        }
        if let Some(parent) = exe.parent()
            && is_dir_writable(parent)
        {
            return Self::UserWritable;
        }
        Self::ReadOnly
    }

    /// Whether in-place self-update is permitted for this install kind.
    pub fn can_self_update(self) -> bool {
        self == Self::UserWritable
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::SystemPackageManager => {
                "managed by system package manager (update via brew/apt/dnf/nix)"
            }
            Self::Snap => "managed by Snap (update via `snap refresh`)",
            Self::Flatpak => "managed by Flatpak (update via `flatpak update`)",
            Self::WindowsStore => "managed by Microsoft Store",
            Self::UserWritable => "user-writable install (self-update allowed)",
            Self::ReadOnly => "read-only install location (re-run installer with permissions)",
        }
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".kraut-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Returns `true` when automatic background update checks are disabled via environment variables.
pub fn auto_update_disabled_by_env() -> bool {
    for var in [
        "DISABLE_AUTOUPDATER",
        "CLAUDE_CODE_DISABLE_AUTO_UPDATE",
        "KRAUT_NO_AUTO_UPDATE",
    ] {
        if let Some(val) = std::env::var_os(var) {
            let s = val.to_string_lossy().trim().to_ascii_lowercase();
            if matches!(s.as_str(), "1" | "true" | "yes" | "on") {
                return true;
            }
        }
    }
    false
}

/// Persistent anti-rollback and cooldown state stored at `~/.kraut/update-state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateState {
    pub last_check_unix: u64,
    pub latest_known_version: String,
    pub highest_version: String,
    pub key_generation: u64,
    pub clock_floor_unix: u64,
    pub last_applied_version: String,
}

impl UpdateState {
    pub fn default_path() -> PathBuf {
        dirs::home_dir()
            .map(|h| h.join(".kraut").join("update-state.json"))
            .unwrap_or_else(|| PathBuf::from(".kraut/update-state.json"))
    }

    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn check_due(&self, now_unix: u64) -> bool {
        now_unix.saturating_sub(self.last_check_unix) >= CHECK_COOLDOWN_SECS
    }
}

/// Staging directory under `~/.kraut/staging` (never read back from untrusted JSON).
pub fn staging_dir() -> PathBuf {
    dirs::home_dir()
        .map(|h| h.join(".kraut").join("staging"))
        .unwrap_or_else(|| PathBuf::from(".kraut/staging"))
}

/// Returns a safe version segment suitable for filenames (`[0-9A-Za-z._-]`, no `..` or separators).
pub fn safe_version(version: &str) -> bool {
    let v = version.trim();
    !v.is_empty()
        && v.len() <= 64
        && !v.contains("..")
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Current OS/arch platform identifier matching Azul's `azul-release-v1` convention.
pub fn current_platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "macos-aarch64",
        ("macos", "x86_64") => "macos-x86_64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        _ => "unknown",
    }
}

/// Rust target triple used in GitHub Release asset filenames.
pub fn current_target_triple() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        _ => None,
    }
}

/// Compares semver-like version strings (`v0.1.3`, `0.1.4`, `0.2.0-rc.1`).
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parse = |s: &str| -> (Vec<u64>, Option<String>) {
        let trimmed = s.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match trimmed.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (trimmed, None),
        };
        let nums = core
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect();
        (nums, pre)
    };
    let (an, ap) = parse(a);
    let (bn, bp) = parse(b);
    let max_len = an.len().max(bn.len());
    for i in 0..max_len {
        let av = an.get(i).copied().unwrap_or(0);
        let bv = bn.get(i).copied().unwrap_or(0);
        match av.cmp(&bv) {
            Ordering::Equal => {}
            ord => return ord,
        }
    }
    match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    }
}

/// Top-level Azul-compatible signed update manifest JSON (`{ "latest": { ... } }`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub latest: SignedReleaseInfo,
}

/// Release metadata and 4-part minisign signature chain matching Azul's `ReleaseInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignedReleaseInfo {
    pub version: String,
    pub download_url: String,
    pub changelog_md: String,
    pub digest: String,
    pub signature: String,
    pub signing_key_statement: String,
    pub signing_key_statement_sig: String,
    pub release_statement: String,
    pub release_statement_sig: String,
}

impl SignedReleaseInfo {
    pub fn has_complete_chain(&self) -> bool {
        !self.signature.trim().is_empty()
            && !self.signing_key_statement.trim().is_empty()
            && !self.signing_key_statement_sig.trim().is_empty()
            && !self.release_statement.trim().is_empty()
            && !self.release_statement_sig.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigningKeyStatement {
    pub pubkey_b64: String,
    pub expires_unix: u64,
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseStatement {
    pub app: String,
    pub version: String,
    pub platform: String,
    pub sha256_hex: String,
    pub released_unix: u64,
    pub min_generation: u64,
}

/// Expected identity checks enforced during release statement verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyExpect {
    pub app: String,
    pub platform: String,
}

/// Parses `azul-signing-key-v1|pubkey=<b64>|expires=<unix>|generation=<n>`.
pub fn parse_signing_key_statement(statement: &str) -> Result<SigningKeyStatement, String> {
    let mut parts = statement.trim().split('|');
    if parts.next() != Some("azul-signing-key-v1") {
        return Err("signing-key statement: expected `azul-signing-key-v1|...`".into());
    }
    let mut pubkey_b64 = None;
    let mut expires_unix = None;
    let mut generation = None;
    for part in parts {
        if let Some(v) = part.strip_prefix("pubkey=") {
            pubkey_b64 = Some(v.to_string());
        } else if let Some(v) = part.strip_prefix("expires=") {
            expires_unix = Some(
                v.parse::<u64>()
                    .map_err(|e| format!("signing-key statement expires: {e}"))?,
            );
        } else if let Some(v) = part.strip_prefix("generation=") {
            generation = Some(
                v.parse::<u64>()
                    .map_err(|e| format!("signing-key statement generation: {e}"))?,
            );
        } else {
            return Err(format!("signing-key statement: unknown field '{part}'"));
        }
    }
    Ok(SigningKeyStatement {
        pubkey_b64: pubkey_b64
            .ok_or_else(|| "signing-key statement missing `pubkey=`".to_string())?,
        expires_unix: expires_unix
            .ok_or_else(|| "signing-key statement missing `expires=`".to_string())?,
        generation: generation
            .ok_or_else(|| "signing-key statement missing `generation=`".to_string())?,
    })
}

/// Parses `azul-release-v1|app=...|version=...|platform=...|sha256=...|released=...|min_generation=...`.
pub fn parse_release_statement(statement: &str) -> Result<ReleaseStatement, String> {
    let mut parts = statement.trim().split('|');
    if parts.next() != Some("azul-release-v1") {
        return Err("release statement: expected `azul-release-v1|...`".into());
    }
    let mut app = None;
    let mut version = None;
    let mut platform = None;
    let mut sha256_hex = None;
    let mut released_unix = None;
    let mut min_generation = None;

    for part in parts {
        let Some((k, v)) = part.split_once('=') else {
            return Err(format!("release statement: field '{part}' has no '='"));
        };
        let dup = || format!("release statement: duplicate field '{k}'");
        match k {
            "app" => {
                if app.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "version" => {
                if version.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "platform" => {
                if platform.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "sha256" => {
                if sha256_hex.replace(v.to_ascii_lowercase()).is_some() {
                    return Err(dup());
                }
            }
            "released" => {
                let parsed = v
                    .parse::<u64>()
                    .map_err(|e| format!("release statement released: {e}"))?;
                if released_unix.replace(parsed).is_some() {
                    return Err(dup());
                }
            }
            "min_generation" => {
                let parsed = v
                    .parse::<u64>()
                    .map_err(|e| format!("release statement min_generation: {e}"))?;
                if min_generation.replace(parsed).is_some() {
                    return Err(dup());
                }
            }
            other => return Err(format!("release statement: unknown field '{other}'")),
        }
    }

    Ok(ReleaseStatement {
        app: app.ok_or_else(|| "release statement missing `app=`".to_string())?,
        version: version.ok_or_else(|| "release statement missing `version=`".to_string())?,
        platform: platform.ok_or_else(|| "release statement missing `platform=`".to_string())?,
        sha256_hex: sha256_hex.ok_or_else(|| "release statement missing `sha256=`".to_string())?,
        released_unix: released_unix
            .ok_or_else(|| "release statement missing `released=`".to_string())?,
        min_generation: min_generation
            .ok_or_else(|| "release statement missing `min_generation=`".to_string())?,
    })
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Computes lowercase SHA-256 hex digest of a file on disk.
pub fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Computes lowercase SHA-384 hex digest (96 hex digits) of a file on disk,
/// matching `tools.azlin.io` / `azci`'s `release-record.sh` convention.
pub fn sha384_file_hex(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha384::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Returns the SHA-384 hex digest (96 lowercase hex chars) of the currently running executable,
/// matching `azci::update::program_sha384()`.
pub fn program_sha384() -> String {
    let own = if cfg!(target_os = "linux") {
        PathBuf::from("/proc/self/exe")
    } else {
        std::env::current_exe().unwrap_or_default()
    };
    sha384_file_hex(&own).unwrap_or_default()
}

/// Verifies a `sha384:<hex>` or raw `<hex>` pin (or `.sha384` sidecar text) against `path`.
pub fn verify_sha384_pin(path: &Path, expected_text: &str) -> Result<String, String> {
    let token = expected_text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches("sha384:")
        .to_ascii_lowercase();
    if token.len() != 96 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("invalid sha384 digest pin: '{expected_text}'"));
    }
    let actual =
        sha384_file_hex(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if actual != token {
        return Err(format!("sha384 mismatch: expected {token}, got {actual}"));
    }
    Ok(actual)
}

/// Verifies a `sha256:<hex>` or raw `<hex>` pin (or `.sha256` sidecar text) against `path`.
pub fn verify_sha256_pin(path: &Path, expected_text: &str) -> Result<String, String> {
    let token = expected_text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches("sha256:")
        .to_ascii_lowercase();
    if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("invalid sha256 digest pin: '{expected_text}'"));
    }
    let actual =
        sha256_file_hex(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if actual != token {
        return Err(format!("sha256 mismatch: expected {token}, got {actual}"));
    }
    Ok(actual)
}

fn verify_with_any_root(
    roots_b64: &[&str],
    payload: &[u8],
    sig: &minisign_verify::Signature,
) -> Result<(), String> {
    if roots_b64.is_empty() {
        return Err("no compiled-in root public keys configured".into());
    }
    let mut last_err = String::from("no matching root key");
    for key_b64 in roots_b64 {
        let pk = match minisign_verify::PublicKey::from_base64(key_b64.trim()) {
            Ok(k) => k,
            Err(e) => {
                last_err = format!("invalid root public key: {e}");
                continue;
            }
        };
        match pk.verify(payload, sig, false) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(last_err)
}

/// Verifies the full 4-part Azul-compatible minisign signature chain against `roots_b64`.
/// Advances `state.key_generation`, `state.highest_version`, and `state.clock_floor_unix`
/// **only** if every single check passes.
pub fn verify_release_chain(
    artifact_path: &Path,
    release: &SignedReleaseInfo,
    roots_b64: &[&str],
    expect: &VerifyExpect,
    state: &mut UpdateState,
    now_unix: u64,
) -> Result<String, String> {
    if roots_b64.is_empty() {
        return Err("no root public key configured (unsigned verification refused)".into());
    }
    if !release.has_complete_chain() {
        return Err(
            "release is missing part of the signature chain (signature / signing_key_statement[_sig] / release_statement[_sig])"
                .into(),
        );
    }

    let now_unix = now_unix.max(state.clock_floor_unix);

    // 1. Root key verifies signing-key statement.
    let stmt_bytes = release.signing_key_statement.as_bytes();
    let stmt_sig = minisign_verify::Signature::decode(&release.signing_key_statement_sig)
        .map_err(|e| format!("signing-key statement signature decode: {e}"))?;
    verify_with_any_root(roots_b64, stmt_bytes, &stmt_sig)
        .map_err(|e| format!("signing-key statement not signed by root key: {e}"))?;

    let key_stmt = parse_signing_key_statement(&release.signing_key_statement)?;
    if now_unix >= key_stmt.expires_unix {
        return Err(format!(
            "signing-key statement expired at unix {} (now {now_unix})",
            key_stmt.expires_unix
        ));
    }
    if key_stmt.generation < state.key_generation {
        return Err(format!(
            "signing-key generation rollback: statement is {}, accepted {}",
            key_stmt.generation, state.key_generation
        ));
    }

    // 2. Signing key verifies artifact bytes while hashing SHA-256 in one pass.
    let signing_pk = minisign_verify::PublicKey::from_base64(&key_stmt.pubkey_b64)
        .map_err(|e| format!("invalid signing public key in statement: {e}"))?;
    let artifact_sig = minisign_verify::Signature::decode(&release.signature)
        .map_err(|e| format!("artifact signature decode: {e}"))?;
    let mut verifier = signing_pk
        .verify_stream(&artifact_sig)
        .map_err(|e| format!("artifact signature init: {e}"))?;
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(artifact_path)
        .map_err(|e| format!("open artifact {}: {e}", artifact_path.display()))?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read artifact: {e}"))?;
        if n == 0 {
            break;
        }
        verifier.update(&buf[..n]);
        hasher.update(&buf[..n]);
    }
    verifier
        .finalize()
        .map_err(|e| format!("artifact signature invalid: {e}"))?;
    let actual_sha = hex_encode(&hasher.finalize());

    // 3. Same signing key verifies release statement binding app, version, platform, and sha256.
    let rel_sig = minisign_verify::Signature::decode(&release.release_statement_sig)
        .map_err(|e| format!("release statement signature decode: {e}"))?;
    signing_pk
        .verify(release.release_statement.as_bytes(), &rel_sig, false)
        .map_err(|e| format!("release statement not signed by signing key: {e}"))?;

    let rel_stmt = parse_release_statement(&release.release_statement)?;
    if rel_stmt.app != expect.app {
        return Err(format!(
            "release statement app mismatch: expected '{}', got '{}'",
            expect.app, rel_stmt.app
        ));
    }
    if rel_stmt.platform != expect.platform {
        return Err(format!(
            "release statement platform mismatch: expected '{}', got '{}'",
            expect.platform, rel_stmt.platform
        ));
    }
    if !release.version.is_empty() && rel_stmt.version != release.version {
        return Err(format!(
            "release statement version mismatch: manifest '{}', statement '{}'",
            release.version, rel_stmt.version
        ));
    }
    if rel_stmt.sha256_hex != actual_sha {
        return Err(format!(
            "release statement sha256 mismatch: expected {}, got {}",
            rel_stmt.sha256_hex, actual_sha
        ));
    }
    if !release.digest.trim().is_empty() {
        let pin = release
            .digest
            .trim()
            .trim_start_matches("sha256:")
            .to_ascii_lowercase();
        if pin != actual_sha {
            return Err(format!(
                "manifest digest mismatch: expected {pin}, got {actual_sha}"
            ));
        }
    }
    if rel_stmt.released_unix > now_unix.saturating_add(MAX_FUTURE_SKEW_SECS) {
        return Err(format!(
            "release statement dated in the future: {} (now {now_unix})",
            rel_stmt.released_unix
        ));
    }
    if rel_stmt.min_generation > key_stmt.generation {
        return Err(format!(
            "release requires signing-key generation >= {}, statement is {}",
            rel_stmt.min_generation, key_stmt.generation
        ));
    }
    if !state.highest_version.is_empty()
        && compare_versions(&rel_stmt.version, &state.highest_version) == Ordering::Less
    {
        return Err(format!(
            "release version rollback: signed {} < highest verified {}",
            rel_stmt.version, state.highest_version
        ));
    }

    // 4. Advance monotonic marks only after every single check passed.
    state.key_generation = state
        .key_generation
        .max(key_stmt.generation)
        .max(rel_stmt.min_generation);
    if state.highest_version.is_empty()
        || compare_versions(&rel_stmt.version, &state.highest_version) == Ordering::Greater
    {
        state.highest_version = rel_stmt.version.clone();
    }
    state.clock_floor_unix = state.clock_floor_unix.max(now_unix);

    Ok(actual_sha)
}

/// CLI helper mirroring Azul's `verify_update_manifest` example for `scripts/sign-release.sh`.
pub fn verify_manifest_file(
    manifest_path: &Path,
    artifact_path: &Path,
    root_pub_b64: &str,
    app: &str,
    platform: &str,
) -> Result<String, String> {
    let meta = std::fs::metadata(manifest_path)
        .map_err(|e| format!("stat manifest {}: {e}", manifest_path.display()))?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err("manifest file exceeds 1 MiB limit".into());
    }
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("read manifest {}: {e}", manifest_path.display()))?;
    let manifest: ReleaseManifest =
        serde_json::from_str(&text).map_err(|e| format!("parse manifest JSON: {e}"))?;
    let mut state = UpdateState::default();
    let now = Utc::now().timestamp().max(0) as u64;
    let roots = [root_pub_b64];
    verify_release_chain(
        artifact_path,
        &manifest.latest,
        &roots,
        &VerifyExpect {
            app: app.to_string(),
            platform: platform.to_string(),
        },
        &mut state,
        now,
    )
}

/// Extracts the `kraut` (or `kraut.exe`) binary from a `.tar.gz` or `.zip` archive into `dest_path`.
pub fn extract_kraut_binary(archive_path: &Path, dest_path: &Path) -> anyhow::Result<()> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name_lower = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let target_name = if cfg!(windows) { "kraut.exe" } else { "kraut" };

    if name_lower.ends_with(".zip") {
        let file = std::fs::File::open(archive_path)?;
        let mut za = zip::ZipArchive::new(file)?;
        for i in 0..za.len() {
            let mut entry = za.by_index(i)?;
            let entry_name = entry.name()?.into_owned();
            let base = Path::new(&entry_name)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if base == target_name || base == "kraut.exe" || base == "kraut" {
                let mut out = std::fs::File::create(dest_path)?;
                let mut limited = entry.by_ref().take(MAX_BINARY_BYTES + 1);
                let copied = std::io::copy(&mut limited, &mut out)?;
                if copied > MAX_BINARY_BYTES {
                    let _ = std::fs::remove_file(dest_path);
                    anyhow::bail!("extracted binary exceeds 512 MiB safety limit");
                }
                set_executable(dest_path)?;
                return Ok(());
            }
        }
        anyhow::bail!(
            "binary '{target_name}' not found inside {}",
            archive_path.display()
        );
    }

    let file = std::fs::File::open(archive_path)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(gz);
    for entry_res in tar_archive.entries()? {
        let entry = entry_res?;
        let path = entry.path()?;
        let base = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if entry.header().entry_type().is_file() && (base == target_name || base == "kraut") {
            let mut out = std::fs::File::create(dest_path)?;
            let mut limited = entry.take(MAX_BINARY_BYTES + 1);
            let copied = std::io::copy(&mut limited, &mut out)?;
            if copied > MAX_BINARY_BYTES {
                let _ = std::fs::remove_file(dest_path);
                anyhow::bail!("extracted binary exceeds 512 MiB safety limit");
            }
            out.flush()?;
            set_executable(dest_path)?;
            return Ok(());
        }
    }
    anyhow::bail!(
        "binary '{target_name}' not found inside {}",
        archive_path.display()
    )
}

#[cfg(unix)]
fn set_executable(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

/// Atomically installs `staged_bin` onto `target_exe`, backing up the previous binary to
/// `<target_exe>.prev` so `kraut update --rollback` can restore it.
pub fn atomic_swap_binary(staged_bin: &Path, target_exe: &Path) -> anyhow::Result<PathBuf> {
    let parent = target_exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("target executable has no parent directory"))?;
    let backup = target_exe.with_extension(if cfg!(windows) { "exe.prev" } else { "prev" });
    let tmp_dest = parent.join(format!(
        ".{}.new.{}",
        target_exe
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "kraut".into()),
        std::process::id()
    ));

    // Stage copy on the same filesystem as target_exe so rename is atomic.
    std::fs::copy(staged_bin, &tmp_dest)?;
    set_executable(&tmp_dest)?;

    if target_exe.exists() {
        let _ = std::fs::remove_file(&backup);
        if let Err(e) = std::fs::rename(target_exe, &backup) {
            let _ = std::fs::remove_file(&tmp_dest);
            return Err(anyhow::anyhow!("failed to back up current binary: {e}"));
        }
    }
    if let Err(e) = std::fs::rename(&tmp_dest, target_exe) {
        // Restore backup if the final rename fails.
        if backup.exists() {
            let _ = std::fs::rename(&backup, target_exe);
        }
        let _ = std::fs::remove_file(&tmp_dest);
        return Err(anyhow::anyhow!("failed to install new binary: {e}"));
    }
    Ok(backup)
}

/// Restores `<target_exe>.prev` back to `target_exe`.
pub fn rollback_binary(target_exe: &Path) -> anyhow::Result<()> {
    let backup = target_exe.with_extension(if cfg!(windows) { "exe.prev" } else { "prev" });
    if !backup.exists() {
        anyhow::bail!("no previous backup found at {}", backup.display());
    }
    let cur_tmp = target_exe.with_extension(if cfg!(windows) {
        "exe.failed"
    } else {
        "failed"
    });
    let _ = std::fs::remove_file(&cur_tmp);
    if target_exe.exists() {
        std::fs::rename(target_exe, &cur_tmp)?;
    }
    if let Err(e) = std::fs::rename(&backup, target_exe) {
        if cur_tmp.exists() {
            let _ = std::fs::rename(&cur_tmp, target_exe);
        }
        return Err(anyhow::anyhow!("rollback failed: {e}"));
    }
    let _ = std::fs::remove_file(&cur_tmp);
    Ok(())
}

/// Result of checking GitHub Releases for a newer version.
#[derive(Debug, Clone)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub update_available: bool,
    pub asset_names: Vec<String>,
}

/// Checks GitHub Releases (latest or a pinned tag) using a short timeout.
pub async fn check_latest_release(
    repo: &str,
    current_version: &str,
    pinned_tag: Option<&str>,
) -> anyhow::Result<UpdateCheckResult> {
    let url = match pinned_tag {
        Some(tag) => format!("https://api.github.com/repos/{repo}/releases/tags/{tag}"),
        None => format!("https://api.github.com/repos/{repo}/releases/latest"),
    };
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent(format!("kraut-code/{current_version}"))
        .build()?;
    let resp = client.get(&url).send().await?.error_for_status()?;
    let val: serde_json::Value = resp.json().await?;
    let latest_version = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow::anyhow!("GitHub release response missing tag_name"))?
        .to_string();
    let release_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let asset_names = val
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("name")
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    let update_available = compare_versions(&latest_version, current_version) == Ordering::Greater;
    Ok(UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version,
        release_url,
        update_available,
        asset_names,
    })
}

/// Downloads a URL to `dest` cleanly with streaming copy.
pub async fn download_to_file(url: &str, dest: &Path) -> anyhow::Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .user_agent(format!("kraut-code/{}", env!("CARGO_PKG_VERSION")))
        .build()?;
    let resp = client.get(url).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    std::fs::write(dest, &bytes)?;
    Ok(())
}

/// Downloads a small text asset (`.sha256`, `.minisig`, statement text) if available.
pub async fn fetch_text_optional(url: &str) -> Option<String> {
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(format!("kraut-code/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.text().await.ok()
}

/// Lightweight startup check respecting 24h cooldown and opt-out env vars.
/// Returns `Some(latest_version)` when a newer release is available.
pub async fn background_check_if_due(current_version: &str) -> Option<String> {
    if auto_update_disabled_by_env() {
        return None;
    }
    let state_path = UpdateState::default_path();
    let mut state = UpdateState::load(&state_path);
    let now = Utc::now().timestamp().max(0) as u64;
    if !state.check_due(now) {
        if !state.latest_known_version.is_empty()
            && compare_versions(&state.latest_known_version, current_version) == Ordering::Greater
        {
            return Some(state.latest_known_version);
        }
        return None;
    }
    let res = check_latest_release(DEFAULT_REPO, current_version, None)
        .await
        .ok()?;
    state.last_check_unix = now;
    state.latest_known_version = res.latest_version.clone();
    let _ = state.save(&state_path);
    if res.update_available {
        Some(res.latest_version)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_prerelease_versions() {
        assert_eq!(compare_versions("v0.1.3", "0.1.2"), Ordering::Greater);
        assert_eq!(compare_versions("0.1.3", "v0.1.3"), Ordering::Equal);
        assert_eq!(compare_versions("0.1.2", "0.1.3"), Ordering::Less);
        assert_eq!(compare_versions("0.2.0", "0.2.0-rc.1"), Ordering::Greater);
        assert_eq!(compare_versions("1.0", "1.0.0"), Ordering::Equal);
    }

    #[test]
    fn detects_managed_vs_user_writable_installs() {
        assert_eq!(
            InstallKind::detect_for(Path::new("/usr/local/bin/kraut"), false),
            InstallKind::SystemPackageManager
        );
        assert_eq!(
            InstallKind::detect_for(Path::new("/opt/homebrew/bin/kraut"), false),
            InstallKind::SystemPackageManager
        );
        assert_eq!(
            InstallKind::detect_for(Path::new("/snap/kraut/1/kraut"), true),
            InstallKind::Snap
        );
        assert_eq!(
            InstallKind::detect_for(
                Path::new("C:\\Program Files\\WindowsApps\\kraut.exe"),
                false
            ),
            InstallKind::WindowsStore
        );
        let tmp = std::env::temp_dir().join(format!("kraut-upd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        assert!(InstallKind::detect_for(&tmp.join("kraut"), false).can_self_update());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn validates_safe_version_strings() {
        assert!(safe_version("v0.1.4"));
        assert!(safe_version("0.2.0-beta.1"));
        assert!(!safe_version("../evil"));
        assert!(!safe_version("a/b"));
        assert!(!safe_version(""));
    }

    #[test]
    fn parses_azul_statements_and_rejects_tampered_fields() {
        let ks = parse_signing_key_statement(
            "azul-signing-key-v1|pubkey=RWTabc|expires=1900000000|generation=3",
        )
        .unwrap();
        assert_eq!(ks.pubkey_b64, "RWTabc");
        assert_eq!(ks.expires_unix, 1_900_000_000);
        assert_eq!(ks.generation, 3);
        assert!(parse_signing_key_statement("bad-prefix|pubkey=x").is_err());

        let rs = parse_release_statement(
            "azul-release-v1|app=kraut|version=0.1.4|platform=macos-aarch64|sha256=deadbeef|released=1700000000|min_generation=2",
        )
        .unwrap();
        assert_eq!(rs.app, "kraut");
        assert_eq!(rs.version, "0.1.4");
        assert_eq!(rs.platform, "macos-aarch64");
        assert_eq!(rs.min_generation, 2);
        assert!(parse_release_statement("azul-release-v1|app=kraut|app=dup|version=1").is_err());
    }

    #[test]
    fn refuses_unsigned_release_and_empty_roots() {
        let tmp = std::env::temp_dir().join(format!("kraut-sig-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let art = tmp.join("kraut.tar.gz");
        std::fs::write(&art, b"binary-bytes").unwrap();
        let rel = SignedReleaseInfo {
            version: "0.1.4".into(),
            ..Default::default()
        };
        let mut st = UpdateState::default();
        let expect = VerifyExpect {
            app: "kraut".into(),
            platform: "macos-aarch64".into(),
        };
        assert!(verify_release_chain(&art, &rel, &[], &expect, &mut st, 100).is_err());
        assert!(
            verify_release_chain(
                &art,
                &rel,
                &["RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"],
                &expect,
                &mut st,
                100
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verifies_sha256_pin_and_detects_mismatch() {
        let tmp = std::env::temp_dir().join(format!("kraut-sha-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("bin");
        std::fs::write(&file, b"hello kraut").unwrap();
        let actual = sha256_file_hex(&file).unwrap();
        assert_eq!(
            verify_sha256_pin(&file, &format!("sha256:{actual}")).unwrap(),
            actual
        );
        assert_eq!(
            verify_sha256_pin(&file, &format!("{actual}  kraut.tar.gz")).unwrap(),
            actual
        );
        assert!(verify_sha256_pin(&file, &"0".repeat(64)).is_err());

        let actual384 = sha384_file_hex(&file).unwrap();
        assert_eq!(actual384.len(), 96);
        assert_eq!(
            verify_sha384_pin(&file, &format!("sha384:{actual384}")).unwrap(),
            actual384
        );
        assert_eq!(
            verify_sha384_pin(&file, &format!("{actual384}  kraut.tar.gz")).unwrap(),
            actual384
        );
        assert!(verify_sha384_pin(&file, &"0".repeat(96)).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn atomic_swap_and_rollback_preserve_previous_binary() {
        let tmp = std::env::temp_dir().join(format!("kraut-swap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let target = tmp.join(if cfg!(windows) { "kraut.exe" } else { "kraut" });
        let staged = tmp.join("kraut-new");
        std::fs::write(&target, b"old-version").unwrap();
        std::fs::write(&staged, b"new-version").unwrap();

        let backup = atomic_swap_binary(&staged, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-version");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old-version");

        rollback_binary(&target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"old-version");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_binary_from_tar_gz() {
        use flate2::{Compression, write::GzEncoder};
        let tmp = std::env::temp_dir().join(format!("kraut-tar-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let archive = tmp.join("kraut.tar.gz");
        let out_bin = tmp.join("extracted-kraut");

        {
            let f = std::fs::File::create(&archive).unwrap();
            let enc = GzEncoder::new(f, Compression::default());
            let mut builder = tar::Builder::new(enc);
            let payload = b"#!/bin/sh\necho ok\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(&mut header, "kraut", &payload[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }

        extract_kraut_binary(&archive, &out_bin).unwrap();
        assert_eq!(std::fs::read(&out_bin).unwrap(), b"#!/bin/sh\necho ok\n");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
