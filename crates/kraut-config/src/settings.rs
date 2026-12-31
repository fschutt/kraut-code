use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse JSON from {path}: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("no API key found (checked {0})")]
    MissingApiKey(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    AcceptEdits,
    Auto,
    BypassPermissions,
    Manual,
    DontAsk,
    Plan,
}

impl std::fmt::Display for PermissionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AcceptEdits => write!(f, "acceptEdits"),
            Self::Auto => write!(f, "auto"),
            Self::BypassPermissions => write!(f, "bypassPermissions"),
            Self::Manual => write!(f, "manual"),
            Self::DontAsk => write!(f, "dontAsk"),
            Self::Plan => write!(f, "plan"),
        }
    }
}

impl std::str::FromStr for PermissionMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "acceptEdits" | "accept-edits" => Ok(Self::AcceptEdits),
            "auto" => Ok(Self::Auto),
            "bypassPermissions" | "bypass-permissions" => Ok(Self::BypassPermissions),
            "manual" | "default" => Ok(Self::Manual),
            "dontAsk" | "dont-ask" => Ok(Self::DontAsk),
            "plan" => Ok(Self::Plan),
            other => Err(format!(
                "invalid permission mode '{other}' (expected: acceptEdits, auto, bypassPermissions, manual, dontAsk, plan)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum EffortLevel {
    Low,
    Medium,
    #[default]
    High,
    XHigh,
    Max,
}

impl std::fmt::Display for EffortLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Low => write!(f, "low"),
            Self::Medium => write!(f, "medium"),
            Self::High => write!(f, "high"),
            Self::XHigh => write!(f, "xhigh"),
            Self::Max => write!(f, "max"),
        }
    }
}

impl std::str::FromStr for EffortLevel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "xhigh" => Ok(Self::XHigh),
            "max" => Ok(Self::Max),
            other => Err(format!(
                "invalid effort level '{other}' (expected: low, medium, high, xhigh, max)"
            )),
        }
    }
}

impl EffortLevel {
    /// Extended thinking budget in tokens when reasoning is enabled.
    pub fn thinking_budget_tokens(self) -> Option<u32> {
        match self {
            Self::Low => None,
            Self::Medium => Some(4_096),
            Self::High => Some(10_240),
            Self::XHigh => Some(20_480),
            Self::Max => Some(32_768),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingSource {
    User,
    Project,
    Local,
}

impl std::str::FromStr for SettingSource {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "user" => Ok(Self::User),
            "project" => Ok(Self::Project),
            "local" => Ok(Self::Local),
            other => Err(format!("unknown setting source '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionsConfig {
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub default_mode: Option<PermissionMode>,
    #[serde(default)]
    pub additional_directories: Vec<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookCommand {
    #[serde(rename = "type", default = "default_hook_type")]
    pub hook_type: String,
    pub command: String,
    #[serde(default)]
    pub timeout: Option<u64>,
}

fn default_hook_type() -> String {
    "command".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookMatcher {
    #[serde(default)]
    pub matcher: Option<String>,
    #[serde(default)]
    pub hooks: Vec<HookCommand>,
}

pub type HooksConfig = BTreeMap<String, Vec<HookMatcher>>;

/// Serializable network access policy for sandboxed execution.
///
/// JSON forms: `"off"`, `"anyPublic"`, or `{"allowlist": ["crates.io", "*.github.com"]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NetworkPolicySettings {
    #[default]
    Off,
    Allowlist(Vec<String>),
    AnyPublic,
}

/// Typed `sandbox` section in `settings.json` (`~/.kraut/settings.json`, `.kraut/settings.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SandboxSettings {
    pub mode: Option<String>,
    pub overlay_cwd: Option<bool>,
    pub read_paths: Vec<String>,
    pub write_paths: Vec<String>,
    pub allowed_env: Vec<String>,
    pub network_read: Option<NetworkPolicySettings>,
    pub network_write: Option<NetworkPolicySettings>,
    pub open_ports: Vec<u16>,
    pub cpu_limit_pct: Option<u32>,
    pub memory_limit_mb: Option<u64>,
    pub timeout_secs: Option<u64>,
    pub prefer_wasix: Option<bool>,
    pub azci_network: Option<String>,
    pub secrets_store: Option<String>,
    pub secrets_read_only: Option<bool>,
    pub cache_url: Option<String>,
}

impl SandboxSettings {
    /// Merge `other` into `self`: scalar `Some(_)` values override, and list fields append
    /// uniquely (matching `deep_merge` semantics for `settings.json`).
    pub fn merge_from(&mut self, other: &Self) {
        if other.mode.is_some() {
            self.mode = other.mode.clone();
        }
        if other.overlay_cwd.is_some() {
            self.overlay_cwd = other.overlay_cwd;
        }
        for p in &other.read_paths {
            if !self.read_paths.contains(p) {
                self.read_paths.push(p.clone());
            }
        }
        for p in &other.write_paths {
            if !self.write_paths.contains(p) {
                self.write_paths.push(p.clone());
            }
        }
        for v in &other.allowed_env {
            if !self.allowed_env.contains(v) {
                self.allowed_env.push(v.clone());
            }
        }
        if other.network_read.is_some() {
            self.network_read = other.network_read.clone();
        }
        if other.network_write.is_some() {
            self.network_write = other.network_write.clone();
        }
        for port in &other.open_ports {
            if !self.open_ports.contains(port) {
                self.open_ports.push(*port);
            }
        }
        if other.cpu_limit_pct.is_some() {
            self.cpu_limit_pct = other.cpu_limit_pct;
        }
        if other.memory_limit_mb.is_some() {
            self.memory_limit_mb = other.memory_limit_mb;
        }
        if other.timeout_secs.is_some() {
            self.timeout_secs = other.timeout_secs;
        }
        if other.prefer_wasix.is_some() {
            self.prefer_wasix = other.prefer_wasix;
        }
        if other.azci_network.is_some() {
            self.azci_network = other.azci_network.clone();
        }
        if other.secrets_store.is_some() {
            self.secrets_store = other.secrets_store.clone();
        }
        if other.secrets_read_only.is_some() {
            self.secrets_read_only = other.secrets_read_only;
        }
        if other.cache_url.is_some() {
            self.cache_url = other.cache_url.clone();
        }
    }
}

/// Configuration for a custom RAG or internal search adapter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RagAdapterConfig {
    pub name: String,
    /// Adapter kind: `"http_json"`, `"command"`, or `"local_dir"`.
    pub kind: String,
    pub url: Option<String>,
    pub method: Option<String>,
    #[serde(alias = "query_param")]
    pub query_param: Option<String>,
    #[serde(alias = "body_template")]
    pub body_template: Option<String>,
    pub headers: BTreeMap<String, String>,
    #[serde(alias = "auth_env")]
    pub auth_env: Option<String>,
    #[serde(alias = "auth_keyring")]
    pub auth_keyring: Option<String>,
    #[serde(alias = "results_pointer")]
    pub results_pointer: Option<String>,
    #[serde(alias = "title_field")]
    pub title_field: Option<String>,
    #[serde(alias = "url_field")]
    pub url_field: Option<String>,
    #[serde(alias = "snippet_field")]
    pub snippet_field: Option<String>,
    pub path: Option<String>,
    pub enabled: Option<bool>,
}

impl RagAdapterConfig {
    /// Returns `true` unless `enabled` is explicitly set to `false`.
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

/// Typed `search` section in `settings.json` (`~/.kraut/settings.json`, `.kraut/settings.json`).
///
/// Kept in `Settings::extra["search"]` and decoded via [`Settings::search_settings`] so legacy
/// callers reading `settings.extra.get("search").and_then(|v| v.get("provider"))` remain valid.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchSettings {
    pub provider: Option<String>,
    /// Ordered layers to query (`"rag"`, `"brave"`, `"x402"`, `"cdp"`, `"ddg"`).
    pub layers: Vec<String>,
    /// When `true`, query all enabled layers and merge/deduplicate results by URL.
    pub merge: Option<bool>,
    #[serde(alias = "rag_adapters")]
    pub rag_adapters: Vec<RagAdapterConfig>,
}

impl SearchSettings {
    /// Merge `other` into `self`: scalar `Some(_)` values override, `layers` appends uniquely,
    /// and `rag_adapters` replaces matching names or appends new adapters.
    pub fn merge_from(&mut self, other: &Self) {
        if other.provider.is_some() {
            self.provider = other.provider.clone();
        }
        for layer in &other.layers {
            if !self.layers.iter().any(|l| l.eq_ignore_ascii_case(layer)) {
                self.layers.push(layer.clone());
            }
        }
        if other.merge.is_some() {
            self.merge = other.merge;
        }
        for adapter in &other.rag_adapters {
            if let Some(existing) = self
                .rag_adapters
                .iter_mut()
                .find(|a| !adapter.name.is_empty() && a.name.eq_ignore_ascii_case(&adapter.name))
            {
                *existing = adapter.clone();
            } else {
                self.rag_adapters.push(adapter.clone());
            }
        }
    }
}

/// Full Claude Code `settings.json`-compatible configuration.
/// Unknown keys are preserved in `extra` so existing Claude configs carry over losslessly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub permissions: PermissionsConfig,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub default_provider: Option<String>,
    #[serde(default)]
    pub effort_level: Option<EffortLevel>,
    #[serde(default)]
    pub thinking: Option<String>,
    #[serde(default)]
    pub thinking_display: Option<String>,
    #[serde(default)]
    pub max_thinking_tokens: Option<u32>,
    #[serde(default)]
    pub fast_mode: Option<bool>,
    #[serde(default)]
    pub task_budget: Option<u32>,
    #[serde(default)]
    pub api_key_helper: Option<String>,
    #[serde(default)]
    pub hooks: HooksConfig,
    #[serde(default)]
    pub enabled_plugins: BTreeMap<String, bool>,
    #[serde(default)]
    pub skill_overrides: BTreeMap<String, Value>,
    #[serde(default)]
    pub model_settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub attribution: Option<Value>,
    #[serde(default)]
    pub tui: Option<String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub editor_mode: Option<String>,
    #[serde(default)]
    pub preferred_notif_channel: Option<String>,
    #[serde(default)]
    pub auto_compact_enabled: Option<bool>,
    #[serde(default)]
    pub idle_compaction: Option<Value>,
    #[serde(default)]
    pub skip_dangerous_mode_permission_prompt: Option<bool>,
    #[serde(default)]
    pub dialog_expiry: Option<Value>,
    #[serde(default)]
    pub cross_session_inbound: Option<Value>,
    #[serde(default)]
    pub agent_push_notif_enabled: Option<bool>,
    #[serde(default)]
    pub verbose: Option<bool>,
    #[serde(default)]
    pub show_mascot: Option<bool>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub max_concurrent_subagents: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxSettings>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Settings {
    /// Load and merge settings from Claude (`~/.claude`, `.claude`) and Kraut (`~/.kraut`, `.kraut`).
    /// Precedence (low -> high): user claude, user kraut, project claude, project kraut,
    /// local claude, local kraut, explicit `--settings` override.
    pub fn load_merged(
        cwd: &Path,
        sources: &[SettingSource],
        override_spec: Option<&str>,
    ) -> Result<(Self, Vec<PathBuf>), ConfigError> {
        let mut merged = Value::Object(serde_json::Map::new());
        let mut loaded_paths = Vec::new();

        let home = dirs::home_dir();
        let candidates: Vec<(SettingSource, PathBuf)> = [
            home.as_ref()
                .map(|h| (SettingSource::User, h.join(".claude").join("settings.json"))),
            home.as_ref()
                .map(|h| (SettingSource::User, h.join(".kraut").join("settings.json"))),
            Some((
                SettingSource::Project,
                cwd.join(".claude").join("settings.json"),
            )),
            Some((
                SettingSource::Project,
                cwd.join(".kraut").join("settings.json"),
            )),
            Some((
                SettingSource::Local,
                cwd.join(".claude").join("settings.local.json"),
            )),
            Some((
                SettingSource::Local,
                cwd.join(".kraut").join("settings.local.json"),
            )),
        ]
        .into_iter()
        .flatten()
        .collect();

        for (src, path) in candidates {
            if !sources.contains(&src) || !path.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|source| ConfigError::Io {
                path: path.clone(),
                source,
            })?;
            let val: Value = serde_json::from_str(&text).map_err(|source| ConfigError::Json {
                path: path.clone(),
                source,
            })?;
            deep_merge(&mut merged, val);
            loaded_paths.push(path);
        }

        if let Some(spec) = override_spec {
            let trimmed = spec.trim();
            let val: Value = if trimmed.starts_with('{') {
                serde_json::from_str(trimmed).map_err(|source| ConfigError::Json {
                    path: PathBuf::from("<--settings>"),
                    source,
                })?
            } else {
                let p = PathBuf::from(trimmed);
                let text = std::fs::read_to_string(&p).map_err(|source| ConfigError::Io {
                    path: p.clone(),
                    source,
                })?;
                loaded_paths.push(p.clone());
                serde_json::from_str(&text)
                    .map_err(|source| ConfigError::Json { path: p, source })?
            };
            deep_merge(&mut merged, val);
        }

        let settings: Settings =
            serde_json::from_value(merged).map_err(|source| ConfigError::Json {
                path: PathBuf::from("<merged-settings>"),
                source,
            })?;
        Ok((settings, loaded_paths))
    }

    pub fn claude_home() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".claude"))
    }

    pub fn kraut_home() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".kraut"))
    }

    /// Decode the `search` section from `extra["search"]` while keeping `extra` intact for
    /// legacy callers checking `settings.extra.get("search").and_then(|v| v.get("provider"))`.
    pub fn search_settings(&self) -> Option<SearchSettings> {
        let val = self.extra.get("search")?;
        serde_json::from_value(val.clone()).ok()
    }
}

fn deep_merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                match a.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        deep_merge(existing, v);
                    }
                    Some(existing) if existing.is_array() && v.is_array() => {
                        if let (Some(ea), Some(va)) = (existing.as_array_mut(), v.as_array()) {
                            for item in va {
                                if !ea.contains(item) {
                                    ea.push(item.clone());
                                }
                            }
                        }
                    }
                    _ => {
                        a.insert(k, v);
                    }
                }
            }
        }
        (a, b) => *a = b,
    }
}

/// Resolve model aliases used by Claude Code (`opus`, `sonnet`, `haiku`, `fable`).
pub fn resolve_model_alias(model: &str) -> String {
    match model.trim().to_ascii_lowercase().as_str() {
        "opus" => "claude-opus-4-6".to_string(),
        "sonnet" => "claude-sonnet-4-6".to_string(),
        "haiku" => "claude-haiku-4-5-20251001".to_string(),
        "fable" => "claude-opus-4-6".to_string(),
        _ => model.trim().to_string(),
    }
}

/// Return the user Kraut settings file path (`~/.kraut/settings.json`).
pub fn user_kraut_settings_path() -> Option<PathBuf> {
    Settings::kraut_home().map(|h| h.join("settings.json"))
}

/// Deep-merge `patch` into `~/.kraut/settings.json`, writing atomically via a `.tmp` file.
pub fn save_user_patch(patch: &Value) -> Result<PathBuf, ConfigError> {
    let path = user_kraut_settings_path().ok_or_else(|| ConfigError::Io {
        path: PathBuf::from("~/.kraut/settings.json"),
        source: std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "could not resolve home directory",
        ),
    })?;
    save_patch_to(&path, patch)?;
    Ok(path)
}

fn save_patch_to(path: &Path, patch: &Value) -> Result<(), ConfigError> {
    let mut base = if path.is_file() {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        serde_json::from_str::<Value>(&text).map_err(|source| ConfigError::Json {
            path: path.to_path_buf(),
            source,
        })?
    } else {
        Value::Object(serde_json::Map::new())
    };

    deep_merge(&mut base, patch.clone());

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let json = serde_json::to_string_pretty(&base).map_err(|source| ConfigError::Json {
        path: path.to_path_buf(),
        source,
    })?;

    let tmp_name = format!(
        "{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "settings.json".to_string())
    );
    let tmp_path = path.with_file_name(tmp_name);
    std::fs::write(&tmp_path, json).map_err(|source| ConfigError::Io {
        path: tmp_path.clone(),
        source,
    })?;
    if let Err(source) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ConfigError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

/// Resolve an API key following Claude Code & mini-cc conventions:
/// 1. `KRAUT_API_KEY` / `ANTHROPIC_API_KEY` env vars
/// 2. `settings.env["ANTHROPIC_API_KEY"]`
/// 3. OS keyring entry (`kraut-code` / `"anthropic"`)
/// 4. `~/.config/kraut/key` or `~/.config/mini-cc/key`
/// 5. `settings.api_key_helper` shell command
pub fn resolve_api_key(settings: &Settings) -> Result<String, ConfigError> {
    for var in ["KRAUT_API_KEY", "ANTHROPIC_API_KEY"] {
        if let Ok(v) = std::env::var(var) {
            let t = v.trim();
            if !t.is_empty() {
                return Ok(t.to_string());
            }
        }
    }
    if let Some(v) = settings.env.get("ANTHROPIC_API_KEY") {
        let t = v.trim();
        if !t.is_empty() {
            return Ok(t.to_string());
        }
    }
    if let Some(k) = crate::keyring_store::get_api_key("anthropic") {
        return Ok(k);
    }
    if let Some(home) = dirs::home_dir() {
        for rel in [".config/kraut/key", ".config/mini-cc/key"] {
            let p = home.join(rel);
            if p.is_file()
                && let Ok(content) = std::fs::read_to_string(&p)
            {
                let t = content.trim();
                if !t.is_empty() {
                    return Ok(t.to_string());
                }
            }
        }
    }
    if let Some(helper) = settings.api_key_helper.as_deref()
        && let Ok(out) = std::process::Command::new("sh")
            .arg("-c")
            .arg(helper)
            .output()
        && out.status.success()
    {
        let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    Err(ConfigError::MissingApiKey(
        "KRAUT_API_KEY, ANTHROPIC_API_KEY, OS keyring (kraut-code/anthropic), ~/.config/kraut/key, ~/.config/mini-cc/key, apiKeyHelper"
            .to_string(),
    ))
}

/// Discover `CLAUDE.md`, `CLAUDE.local.md`, `KRAUT.md`, and `AGENTS.md` files
/// from `cwd` up to the filesystem root, plus `~/.claude/CLAUDE.md` and `~/.kraut/KRAUT.md`.
pub fn discover_context_files(cwd: &Path, extra_dirs: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let mut push_if_file = |p: PathBuf| {
        if p.is_file()
            && seen.insert(p.clone())
            && let Ok(text) = std::fs::read_to_string(&p)
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                found.push((p, trimmed.to_string()));
            }
        }
    };

    if let Some(home) = dirs::home_dir() {
        push_if_file(home.join(".claude").join("CLAUDE.md"));
        push_if_file(home.join(".kraut").join("KRAUT.md"));
    }

    let mut dirs_chain: Vec<PathBuf> = cwd.ancestors().map(Path::to_path_buf).collect();
    dirs_chain.reverse();
    for dir in dirs_chain {
        for name in [
            "CLAUDE.md",
            ".claude/CLAUDE.md",
            "CLAUDE.local.md",
            "KRAUT.md",
            ".kraut/KRAUT.md",
            "AGENTS.md",
        ] {
            push_if_file(dir.join(name));
        }
    }
    for dir in extra_dirs {
        for name in ["CLAUDE.md", "KRAUT.md", "AGENTS.md"] {
            push_if_file(dir.join(name));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_resolution_matches_claude() {
        assert_eq!(resolve_model_alias("sonnet"), "claude-sonnet-4-6");
        assert_eq!(resolve_model_alias("opus"), "claude-opus-4-6");
        assert_eq!(resolve_model_alias("custom-model-1"), "custom-model-1");
    }

    #[test]
    fn deep_merge_preserves_arrays_and_extra_keys() {
        let mut base = serde_json::json!({
            "model": "sonnet",
            "permissions": { "allow": ["Read"] },
            "customClaudeKey": true
        });
        let overlay = serde_json::json!({
            "model": "opus",
            "permissions": { "allow": ["Read", "Edit"], "deny": ["Bash(rm -rf *)"] }
        });
        deep_merge(&mut base, overlay);
        assert_eq!(base["model"], "opus");
        assert_eq!(base["customClaudeKey"], true);
        assert_eq!(
            base["permissions"]["allow"],
            serde_json::json!(["Read", "Edit"])
        );
        assert_eq!(
            base["permissions"]["deny"],
            serde_json::json!(["Bash(rm -rf *)"])
        );
    }

    #[test]
    fn permission_mode_roundtrip() {
        for m in [
            PermissionMode::AcceptEdits,
            PermissionMode::Auto,
            PermissionMode::BypassPermissions,
            PermissionMode::Manual,
            PermissionMode::DontAsk,
            PermissionMode::Plan,
        ] {
            let s = m.to_string();
            assert_eq!(s.parse::<PermissionMode>().unwrap(), m);
        }
    }

    #[test]
    fn save_user_patch_merges_without_clobbering() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kraut_settings_test_{}_{}",
            std::process::id(),
            nanos
        ));
        let path = dir.join("settings.json");

        // Initial write creates parent dir and file cleanly.
        save_patch_to(
            &path,
            &serde_json::json!({
                "model": "sonnet",
                "theme": "dark",
                "permissions": { "allow": ["Read"] },
                "customKey": 42
            }),
        )
        .expect("initial patch");

        // Second patch updates one field and nests into permissions without clobbering siblings.
        save_patch_to(
            &path,
            &serde_json::json!({
                "model": "ant:opus",
                "defaultProvider": "anthropic",
                "permissions": { "allow": ["Edit"] }
            }),
        )
        .expect("second patch");

        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read settings"))
                .expect("parse settings");
        assert_eq!(saved["model"], "ant:opus");
        assert_eq!(saved["defaultProvider"], "anthropic");
        assert_eq!(saved["theme"], "dark");
        assert_eq!(saved["customKey"], 42);
        assert_eq!(
            saved["permissions"]["allow"],
            serde_json::json!(["Read", "Edit"])
        );
        assert!(
            !dir.join("settings.json.tmp").exists(),
            "temporary file should be renamed away"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sandbox_settings_deserialize_legacy_and_full() {
        let none_settings: Settings = serde_json::from_str("{}").expect("empty settings");
        assert!(none_settings.sandbox.is_none());

        let legacy: Settings =
            serde_json::from_str(r#"{"sandbox": {"mode": "auto"}}"#).expect("legacy sandbox");
        let sb = legacy.sandbox.expect("sandbox present");
        assert_eq!(sb.mode.as_deref(), Some("auto"));
        assert!(sb.read_paths.is_empty());
        assert!(sb.network_read.is_none());
        assert!(sb.secrets_store.is_none());
        assert!(sb.secrets_read_only.is_none());
        assert!(sb.cache_url.is_none());

        let full: Settings = serde_json::from_str(
            r#"{
                "sandbox": {
                    "mode": "strict",
                    "overlayCwd": true,
                    "readPaths": ["/opt/data"],
                    "writePaths": ["/tmp/out"],
                    "allowedEnv": ["PATH", "HOME"],
                    "networkRead": {"allowlist": ["crates.io", "*.github.com"]},
                    "networkWrite": "off",
                    "openPorts": [3000, 8080],
                    "cpuLimitPct": 50,
                    "memoryLimitMb": 1024,
                    "timeoutSecs": 90,
                    "preferWasix": true,
                    "azciNetwork": "home",
                    "secretsStore": "azlin",
                    "secretsReadOnly": true,
                    "cacheUrl": "https://cache.azlin.io"
                }
            }"#,
        )
        .expect("full sandbox");
        let mut merged = sb;
        merged.merge_from(&full.sandbox.expect("full present"));
        assert_eq!(merged.mode.as_deref(), Some("strict"));
        assert_eq!(merged.overlay_cwd, Some(true));
        assert_eq!(merged.read_paths, vec!["/opt/data"]);
        assert_eq!(merged.open_ports, vec![3000, 8080]);
        assert_eq!(
            merged.network_read,
            Some(NetworkPolicySettings::Allowlist(vec![
                "crates.io".into(),
                "*.github.com".into()
            ]))
        );
        assert_eq!(merged.network_write, Some(NetworkPolicySettings::Off));
        assert_eq!(merged.azci_network.as_deref(), Some("home"));
        assert_eq!(merged.secrets_store.as_deref(), Some("azlin"));
        assert_eq!(merged.secrets_read_only, Some(true));
        assert_eq!(merged.cache_url.as_deref(), Some("https://cache.azlin.io"));
    }

    #[test]
    fn show_mascot_defaults_to_none_and_deserializes_camel_case() {
        let empty: Settings = serde_json::from_str("{}").expect("empty settings");
        assert_eq!(empty.show_mascot, None);

        let enabled: Settings =
            serde_json::from_str(r#"{"showMascot": true}"#).expect("showMascot settings");
        assert_eq!(enabled.show_mascot, Some(true));
    }

    #[test]
    fn max_concurrent_subagents_defaults_and_deserializes_camel_case() {
        let empty: Settings = serde_json::from_str("{}").expect("empty settings");
        assert_eq!(empty.max_concurrent_subagents, None);

        let configured: Settings = serde_json::from_str(r#"{"maxConcurrentSubagents": 8}"#)
            .expect("maxConcurrentSubagents settings");
        assert_eq!(configured.max_concurrent_subagents, Some(8));
    }

    #[test]
    fn search_settings_decode_legacy_and_layered_while_preserving_extra() {
        let legacy: Settings =
            serde_json::from_str(r#"{"search": {"provider": "ddg"}}"#).expect("legacy search");
        assert_eq!(
            legacy
                .extra
                .get("search")
                .and_then(|v| v.get("provider"))
                .and_then(|v| v.as_str()),
            Some("ddg")
        );
        let mut merged = legacy.search_settings().expect("decoded legacy search");
        assert_eq!(merged.provider.as_deref(), Some("ddg"));
        assert!(merged.layers.is_empty());
        assert_eq!(merged.merge, None);

        let full: Settings = serde_json::from_str(
            r#"{
                "search": {
                    "provider": "layered",
                    "layers": ["rag", "brave", "ddg"],
                    "merge": true,
                    "rag_adapters": [
                        {
                            "name": "docs",
                            "kind": "local_dir",
                            "path": "/tmp/docs",
                            "enabled": true
                        },
                        {
                            "name": "corp-api",
                            "kind": "http_json",
                            "url": "https://search.internal.example/query",
                            "method": "POST",
                            "query_param": "q",
                            "body_template": "{\"q\":\"{query}\",\"limit\":{count}}",
                            "headers": {"X-App": "kraut"},
                            "auth_env": "CORP_SEARCH_TOKEN",
                            "results_pointer": "/data/items",
                            "title_field": "heading",
                            "url_field": "href",
                            "snippet_field": "excerpt"
                        }
                    ]
                }
            }"#,
        )
        .expect("full search");
        merged.merge_from(&full.search_settings().expect("decoded full search"));
        assert_eq!(merged.provider.as_deref(), Some("layered"));
        assert_eq!(merged.layers, vec!["rag", "brave", "ddg"]);
        assert_eq!(merged.merge, Some(true));
        assert_eq!(merged.rag_adapters.len(), 2);
        assert_eq!(merged.rag_adapters[0].name, "docs");
        assert!(merged.rag_adapters[0].is_enabled());
        assert_eq!(
            merged.rag_adapters[1].results_pointer.as_deref(),
            Some("/data/items")
        );
        assert_eq!(
            merged.rag_adapters[1].auth_env.as_deref(),
            Some("CORP_SEARCH_TOKEN")
        );
    }
}
