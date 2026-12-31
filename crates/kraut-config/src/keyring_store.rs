//! OS keyring credential storage & lifecycle manager for Kraut Code API keys.
//!
//! Uses service name `"kraut-code"` with the canonical provider id as the active
//! account name (and `"<provider>:<label>"` for additional stored keys).
//! Metadata (masked previews, status, stale flags, fingerprints — NEVER raw
//! secrets) is persisted to `~/.kraut/key-index.json`.

use crate::providers::BUILTIN_PROVIDERS;
use crate::settings::Settings;
use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SERVICE_NAME: &str = "kraut-code";

/// Lifecycle state of a stored API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum KeyStatus {
    #[default]
    Active,
    Stale,
    Invalid,
}

impl std::fmt::Display for KeyStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Active => f.write_str("active"),
            Self::Stale => f.write_str("stale"),
            Self::Invalid => f.write_str("invalid"),
        }
    }
}

/// Safe metadata for a key stored in the OS keyring (never contains the secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredKeyMeta {
    pub provider: String,
    pub label: String,
    pub masked: String,
    pub fingerprint: String,
    #[serde(default)]
    pub status: KeyStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub created_epoch: u64,
    #[serde(default)]
    pub last_used_epoch: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct KeyIndex {
    #[serde(default)]
    keys: Vec<StoredKeyMeta>,
}

/// A plaintext API key discovered outside the OS keyring (env var, settings.env, or keyfile).
/// Never stores the raw secret — only safe metadata for warnings and decision screens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredKey {
    /// Canonical provider id implied by the env var / file location.
    pub expected_provider: String,
    /// Provider auto-detected from the key prefix, if recognized (e.g. `sk-ant-` -> `anthropic`).
    pub detected_provider: Option<String>,
    /// True if the detected prefix belongs to a different provider than `expected_provider`.
    pub mismatch: bool,
    /// Human-readable source (e.g. `env:ANTHROPIC_API_KEY`, `file:~/.config/kraut/key`).
    pub source: String,
    /// Masked preview (e.g. `sk-ant-...ab12`).
    pub masked: String,
    pub fingerprint: String,
    /// Whether this exact fingerprint is already saved in the OS keyring index.
    pub already_in_keyring: bool,
    /// Whether this key lives in a plaintext file on disk.
    pub is_plaintext_file: bool,
}

/// Return a masked preview of an API key suitable for display/logging.
pub fn mask_key(key: &str) -> String {
    let trimmed = key.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 10 {
        return "••••".to_string();
    }
    let head: String = chars.iter().take(7).collect();
    let tail: String = chars
        .iter()
        .rev()
        .take(4)
        .copied()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

/// Short non-reversible fingerprint (16 hex chars) for deduplicating keys without storing secrets.
pub fn key_fingerprint(key: &str) -> String {
    // 64-bit FNV-1a over trimmed bytes (fast, deterministic, zero extra deps).
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in key.trim().as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Auto-detect the canonical provider ID from well-known API key prefixes.
///
/// Always checks more-specific prefixes (like `sk-ant-`, `sk-or-`) before generic `sk-`.
pub fn detect_provider_from_key(key: &str) -> Option<&'static str> {
    let k = key.trim();
    if k.is_empty() {
        return None;
    }
    if k.starts_with("sk-ant-") {
        Some("anthropic")
    } else if k.starts_with("sk-or-v1-") || k.starts_with("sk-or-") {
        Some("openrouter")
    } else if k.starts_with("AIza") {
        Some("gemini")
    } else if k.starts_with("gsk_") {
        Some("groq")
    } else if k.starts_with("xai-") {
        Some("xai")
    } else if k.starts_with("hf_") {
        Some("huggingface")
    } else if k.starts_with("fw_") {
        Some("fireworks")
    } else if k.starts_with("cpk_") {
        Some("chutes")
    } else if k.starts_with("tgp_v1_") {
        Some("together")
    } else if k.starts_with("oc_sk_") {
        Some("opencode")
    } else if k.starts_with("nvapi-") {
        Some("nvidia")
    } else if k.starts_with("ghp_") || k.starts_with("github_pat_") {
        Some("github")
    } else if k.starts_with("sk-proj-") || k.starts_with("sk-svcacct-") {
        Some("openai")
    } else if k.starts_with("sk-") && k.len() >= 32 {
        // Generic OpenAI-style key (after ruling out Anthropic & OpenRouter above).
        Some("openai")
    } else {
        None
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn key_index_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kraut")
        .join("key-index.json")
}

fn load_index_at(path: &Path) -> KeyIndex {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_index_at(path: &Path, idx: &KeyIndex) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(idx).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

fn keyring_account(provider: &str, label: &str) -> String {
    if label == "default" || label.is_empty() {
        provider.to_string()
    } else {
        format!("{provider}:{label}")
    }
}

/// Store an API key for `provider` in the OS keyring and record safe metadata in `key-index.json`.
pub fn set_api_key(provider: &str, key: &str) -> Result<(), String> {
    save_labeled_key(provider, "default", key, true)
}

/// Store a labeled API key for `provider` in the OS keyring (supporting multiple keys per provider).
/// When `make_active` is true, also updates the canonical active slot (`<provider>`).
pub fn save_labeled_key(
    provider: &str,
    label: &str,
    key: &str,
    make_active: bool,
) -> Result<(), String> {
    let provider = provider.trim();
    let label = if label.trim().is_empty() {
        "default"
    } else {
        label.trim()
    };
    if provider.is_empty() {
        return Err("provider id cannot be empty".to_string());
    }
    let key = key.trim();
    if key.is_empty() {
        return Err("API key cannot be empty".to_string());
    }

    let account = keyring_account(provider, label);
    let entry = Entry::new(SERVICE_NAME, &account).map_err(|e| e.to_string())?;
    entry.set_password(key).map_err(|e| e.to_string())?;

    if make_active && label != "default" {
        let active_entry = Entry::new(SERVICE_NAME, provider).map_err(|e| e.to_string())?;
        active_entry.set_password(key).map_err(|e| e.to_string())?;
    }

    let path = key_index_path();
    let mut idx = load_index_at(&path);
    upsert_key_meta(&mut idx, provider, label, key, make_active, now_epoch());
    let _ = save_index_at(&path, &idx);
    Ok(())
}

fn upsert_key_meta(
    idx: &mut KeyIndex,
    provider: &str,
    label: &str,
    key: &str,
    make_active: bool,
    now: u64,
) {
    let fp = key_fingerprint(key);
    let masked = mask_key(key);
    if make_active {
        for m in &mut idx.keys {
            if m.provider == provider {
                m.active = false;
            }
        }
    }
    if let Some(existing) = idx
        .keys
        .iter_mut()
        .find(|m| m.provider == provider && m.label == label)
    {
        existing.masked = masked;
        existing.fingerprint = fp;
        existing.status = KeyStatus::Active;
        existing.last_error = None;
        existing.active = make_active || existing.active;
        existing.last_used_epoch = now;
    } else {
        idx.keys.push(StoredKeyMeta {
            provider: provider.to_string(),
            label: label.to_string(),
            masked,
            fingerprint: fp,
            status: KeyStatus::Active,
            last_error: None,
            active: make_active,
            created_epoch: now,
            last_used_epoch: now,
        });
    }
}

/// Retrieve the active API key for `provider` from the OS keyring.
///
/// Returns `None` cleanly if the entry is missing, empty, or the keyring is unavailable.
pub fn get_api_key(provider: &str) -> Option<String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return None;
    }
    let entry = Entry::new(SERVICE_NAME, provider).ok()?;
    match entry.get_password() {
        Ok(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Err(_) => None,
    }
}

/// Store an arbitrary secret (e.g. a PQC root signing key hex blob) in the OS keyring
/// under a dedicated account label, without altering the API key index.
pub fn store_named_secret(account: &str, value: &str) -> Result<(), String> {
    let account = account.trim();
    if account.is_empty() {
        return Err("keyring account cannot be empty".to_string());
    }
    let entry = Entry::new(SERVICE_NAME, account).map_err(|e| e.to_string())?;
    entry.set_password(value).map_err(|e| e.to_string())
}

/// Retrieve a secret previously saved with `store_named_secret` from the OS keyring.
pub fn get_named_secret(account: &str) -> Option<String> {
    let account = account.trim();
    if account.is_empty() {
        return None;
    }
    let entry = Entry::new(SERVICE_NAME, account).ok()?;
    match entry.get_password() {
        Ok(value) if !value.trim().is_empty() => Some(value),
        _ => None,
    }
}

/// Delete the active API key for `provider` from the OS keyring.
///
/// Deleting a missing entry succeeds as a no-op.
pub fn delete_api_key(provider: &str) -> Result<(), String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return Err("provider id cannot be empty".to_string());
    }
    let entry = Entry::new(SERVICE_NAME, provider).map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => {}
        Err(e) => return Err(e.to_string()),
    }
    let path = key_index_path();
    let mut idx = load_index_at(&path);
    idx.keys
        .retain(|m| !(m.provider == provider && (m.active || m.label == "default")));
    let _ = save_index_at(&path, &idx);
    Ok(())
}

/// Delete a specific labeled key for `provider` from the OS keyring and index.
pub fn delete_labeled_key(provider: &str, label: &str) -> Result<(), String> {
    let account = keyring_account(provider.trim(), label.trim());
    let entry = Entry::new(SERVICE_NAME, &account).map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => {}
        Err(e) => return Err(e.to_string()),
    }
    let path = key_index_path();
    let mut idx = load_index_at(&path);
    idx.keys
        .retain(|m| !(m.provider == provider.trim() && m.label == label.trim()));
    let _ = save_index_at(&path, &idx);
    Ok(())
}

/// Switch the active key for `provider` to an existing labeled key in the OS keyring.
pub fn set_active_key(provider: &str, label: &str) -> Result<(), String> {
    let provider = provider.trim();
    let label = label.trim();
    let account = keyring_account(provider, label);
    let src_entry = Entry::new(SERVICE_NAME, &account).map_err(|e| e.to_string())?;
    let secret = src_entry.get_password().map_err(|e| e.to_string())?;
    let dst_entry = Entry::new(SERVICE_NAME, provider).map_err(|e| e.to_string())?;
    dst_entry.set_password(&secret).map_err(|e| e.to_string())?;

    let path = key_index_path();
    let mut idx = load_index_at(&path);
    for m in &mut idx.keys {
        if m.provider == provider {
            m.active = m.label == label;
            if m.active {
                m.last_used_epoch = now_epoch();
            }
        }
    }
    let _ = save_index_at(&path, &idx);
    Ok(())
}

/// Mark the active key for `provider` as stale/invalid after an auth error (401/403).
pub fn mark_key_stale(provider: &str, reason: &str) {
    let provider = provider.trim();
    if provider.is_empty() {
        return;
    }
    let path = key_index_path();
    let mut idx = load_index_at(&path);
    if mark_stale_in_index(&mut idx, provider, reason, now_epoch()) {
        let _ = save_index_at(&path, &idx);
    }
}

fn mark_stale_in_index(idx: &mut KeyIndex, provider: &str, reason: &str, now: u64) -> bool {
    let truncated: String = reason.chars().take(160).collect();
    let mut changed = false;
    for m in &mut idx.keys {
        if m.provider == provider && (m.active || m.label == "default") {
            m.status = KeyStatus::Stale;
            m.last_error = Some(truncated.clone());
            m.last_used_epoch = now;
            changed = true;
        }
    }
    changed
}

/// Clear the stale flag on the active key for `provider` after a successful API call.
pub fn mark_key_healthy(provider: &str) {
    let provider = provider.trim();
    let path = key_index_path();
    let mut idx = load_index_at(&path);
    let mut changed = false;
    for m in &mut idx.keys {
        if m.provider == provider && m.active && m.status != KeyStatus::Active {
            m.status = KeyStatus::Active;
            m.last_error = None;
            m.last_used_epoch = now_epoch();
            changed = true;
        }
    }
    if changed {
        let _ = save_index_at(&path, &idx);
    }
}

/// List metadata for all keys tracked in `~/.kraut/key-index.json` (no secrets).
pub fn list_all_key_meta() -> Vec<StoredKeyMeta> {
    load_index_at(&key_index_path()).keys
}

/// List metadata for keys belonging to a specific `provider`.
pub fn list_keys_for_provider(provider: &str) -> Vec<StoredKeyMeta> {
    let p = provider.trim();
    list_all_key_meta()
        .into_iter()
        .filter(|m| m.provider == p)
        .collect()
}

/// Delete all keys marked `Stale` or `Invalid` from the OS keyring.
/// Returns the list of removed `(provider, label, masked)` tuples.
pub fn prune_stale_keys(dry_run: bool) -> Result<Vec<(String, String, String)>, String> {
    let path = key_index_path();
    let mut idx = load_index_at(&path);
    let stale: Vec<StoredKeyMeta> = idx
        .keys
        .iter()
        .filter(|m| m.status != KeyStatus::Active)
        .cloned()
        .collect();
    if dry_run {
        return Ok(stale
            .into_iter()
            .map(|m| (m.provider, m.label, m.masked))
            .collect());
    }
    let mut removed = Vec::new();
    for m in &stale {
        let account = keyring_account(&m.provider, &m.label);
        if let Ok(entry) = Entry::new(SERVICE_NAME, &account) {
            match entry.delete_credential() {
                Ok(()) | Err(KeyringError::NoEntry) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        removed.push((m.provider.clone(), m.label.clone(), m.masked.clone()));
    }
    idx.keys.retain(|m| m.status == KeyStatus::Active);
    save_index_at(&path, &idx)?;
    Ok(removed)
}

/// Scan standard environment variables, `settings.env`, and legacy plaintext keyfiles
/// (`~/.config/kraut/key`, `~/.config/mini-cc/key`) for loose API keys lying outside the keyring.
///
/// Never returns raw secrets.
pub fn discover_loose_keys(settings: &Settings) -> Vec<DiscoveredKey> {
    let index = load_index_at(&key_index_path());
    let known_fps: std::collections::HashSet<&str> =
        index.keys.iter().map(|m| m.fingerprint.as_str()).collect();
    let mut out = Vec::new();

    for desc in BUILTIN_PROVIDERS {
        for var in desc.env_vars {
            if let Ok(val) = std::env::var(var)
                && !val.trim().is_empty()
            {
                let detected = detect_provider_from_key(&val).map(str::to_string);
                let mismatch = detected.as_deref().is_some_and(|d| d != desc.id);
                let fp = key_fingerprint(&val);
                out.push(DiscoveredKey {
                    expected_provider: desc.id.to_string(),
                    detected_provider: detected,
                    mismatch,
                    source: format!("env:{var}"),
                    masked: mask_key(&val),
                    already_in_keyring: known_fps.contains(fp.as_str()),
                    fingerprint: fp,
                    is_plaintext_file: false,
                });
            }
            if let Some(val) = settings.env.get(*var)
                && !val.trim().is_empty()
            {
                let detected = detect_provider_from_key(val).map(str::to_string);
                let mismatch = detected.as_deref().is_some_and(|d| d != desc.id);
                let fp = key_fingerprint(val);
                out.push(DiscoveredKey {
                    expected_provider: desc.id.to_string(),
                    detected_provider: detected,
                    mismatch,
                    source: format!("settings.env:{var}"),
                    masked: mask_key(val),
                    already_in_keyring: known_fps.contains(fp.as_str()),
                    fingerprint: fp,
                    is_plaintext_file: false,
                });
            }
        }
    }

    if let Some(home) = dirs::home_dir() {
        for rel in [".config/kraut/key", ".config/mini-cc/key"] {
            let p = home.join(rel);
            if p.is_file()
                && let Ok(content) = fs::read_to_string(&p)
                && !content.trim().is_empty()
            {
                let detected = detect_provider_from_key(&content).map(str::to_string);
                let mismatch = detected.as_deref().is_some_and(|d| d != "anthropic");
                let fp = key_fingerprint(&content);
                out.push(DiscoveredKey {
                    expected_provider: "anthropic".to_string(),
                    detected_provider: detected,
                    mismatch,
                    source: format!("file:~/{rel}"),
                    masked: mask_key(&content),
                    already_in_keyring: known_fps.contains(fp.as_str()),
                    fingerprint: fp,
                    is_plaintext_file: true,
                });
            }
        }
    }

    out
}

/// Import a discovered loose key into the OS keyring under its auto-detected provider
/// (unless `provider_override` is given). Optionally removes a plaintext keyfile after saving.
/// Returns `(provider, masked_preview, removed_file)`.
pub fn import_loose_key(
    source: &str,
    provider_override: Option<&str>,
    settings: &Settings,
    remove_plaintext_file: bool,
) -> Result<(String, String, bool), String> {
    let (raw, expected, file_path) = if let Some(var) = source.strip_prefix("env:") {
        let v = std::env::var(var).map_err(|_| format!("env var '{var}' is not set"))?;
        let exp = BUILTIN_PROVIDERS
            .iter()
            .find(|d| d.env_vars.contains(&var))
            .map(|d| d.id)
            .unwrap_or("anthropic");
        (v, exp.to_string(), None)
    } else if let Some(var) = source.strip_prefix("settings.env:") {
        let v = settings
            .env
            .get(var)
            .cloned()
            .ok_or_else(|| format!("settings.env.{var} is not set"))?;
        let exp = BUILTIN_PROVIDERS
            .iter()
            .find(|d| d.env_vars.contains(&var))
            .map(|d| d.id)
            .unwrap_or("anthropic");
        (v, exp.to_string(), None)
    } else if let Some(rel) = source.strip_prefix("file:~/") {
        let home = dirs::home_dir().ok_or_else(|| "cannot resolve home directory".to_string())?;
        let p = home.join(rel);
        let v =
            fs::read_to_string(&p).map_err(|e| format!("failed to read {}: {e}", p.display()))?;
        (v, "anthropic".to_string(), Some(p))
    } else {
        return Err(format!("unsupported key source '{source}'"));
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("key from '{source}' is empty"));
    }

    let provider = provider_override
        .map(str::to_string)
        .or_else(|| detect_provider_from_key(trimmed).map(str::to_string))
        .unwrap_or(expected);

    let masked = mask_key(trimmed);
    set_api_key(&provider, trimmed)?;

    let mut removed_file = false;
    if remove_plaintext_file
        && let Some(p) = file_path
        && fs::remove_file(&p).is_ok()
    {
        removed_file = true;
    }

    Ok((provider, masked, removed_file))
}

/// Return the subset of `candidates` that currently have a non-empty entry in the OS keyring,
/// without returning any secret values.
pub fn list_configured_providers(candidates: &[&str]) -> Vec<String> {
    candidates
        .iter()
        .filter(|id| get_api_key(id).is_some())
        .map(|id| (*id).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_api_key_returns_none_for_nonexistent_provider() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let id = format!("__kraut_nonexistent_{}_{}", std::process::id(), nanos);
        assert_eq!(get_api_key(&id), None);
        assert!(list_configured_providers(&[id.as_str()]).is_empty());
    }

    #[test]
    fn detect_provider_from_key_prefixes() {
        assert_eq!(
            detect_provider_from_key("sk-ant-api03-abcdef123456"),
            Some("anthropic")
        );
        assert_eq!(
            detect_provider_from_key("sk-or-v1-abcdef123456"),
            Some("openrouter")
        );
        assert_eq!(
            detect_provider_from_key("AIzaSyABCDEF1234567890"),
            Some("gemini")
        );
        assert_eq!(detect_provider_from_key("gsk_abcdef123456"), Some("groq"));
        assert_eq!(detect_provider_from_key("xai-abcdef123456"), Some("xai"));
        assert_eq!(
            detect_provider_from_key("hf_abcdef123456"),
            Some("huggingface")
        );
        assert_eq!(
            detect_provider_from_key("oc_sk_abcdef123456"),
            Some("opencode")
        );
        assert_eq!(
            detect_provider_from_key("nvapi-abcdef123456"),
            Some("nvidia")
        );
        assert_eq!(detect_provider_from_key("ghp_abcdef123456"), Some("github"));
        assert_eq!(
            detect_provider_from_key("sk-proj-abcdef1234567890"),
            Some("openai")
        );
        assert_eq!(
            detect_provider_from_key("sk-0123456789abcdef0123456789abcdef"),
            Some("openai")
        );
        assert_eq!(detect_provider_from_key("random-token"), None);
    }

    #[test]
    fn mask_key_hides_middle_and_short_keys() {
        assert_eq!(mask_key("sk-ant-api03-1234567890abcd"), "sk-ant-...abcd");
        assert_eq!(mask_key("short"), "••••");
    }

    #[test]
    fn key_index_tracks_multiple_keys_and_stale_status() {
        let mut idx = KeyIndex::default();
        upsert_key_meta(
            &mut idx,
            "anthropic",
            "default",
            "sk-ant-old-111111",
            true,
            10,
        );
        upsert_key_meta(
            &mut idx,
            "anthropic",
            "work",
            "sk-ant-work-222222",
            true,
            20,
        );
        assert_eq!(idx.keys.len(), 2);
        assert!(!idx.keys[0].active);
        assert!(idx.keys[1].active);

        assert!(mark_stale_in_index(
            &mut idx,
            "anthropic",
            "401 invalid",
            30
        ));
        assert_eq!(idx.keys[1].status, KeyStatus::Stale);
        assert_eq!(idx.keys[1].last_error.as_deref(), Some("401 invalid"));
    }
}
