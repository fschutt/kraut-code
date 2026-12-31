#![allow(dead_code)]

use crate::tui_v2::theme::{Theme, ThemeId};
use chrono::Timelike;
use kraut_core::{AccessNeed, AzciActionKind, NetworkAccess, SandboxPolicy};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// Interactive target mapped to a rendered viewport rectangle for mouse clicks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickTarget {
    EffortHint,
    FooterBackground,
    FooterSandbox,
    JumpToBottom,
    ToolEntry(usize),
    SlashOption(usize),
    ModalOption(usize),
    ModalTab(usize),
    SandboxNeedAction {
        idx: usize,
        allow: bool,
    },
    BackgroundAction {
        idx: usize,
        action: BackgroundActionKind,
    },
    BackgroundConcurrencyDelta(i8),
}

/// Lightweight clickable screen region cleared and repopulated on every render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickRegion {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub target: ClickTarget,
}

impl ClickRegion {
    pub fn contains(&self, col: u16, row: u16) -> bool {
        col >= self.x
            && col < self.x.saturating_add(self.width)
            && row >= self.y
            && row < self.y.saturating_add(self.height)
    }
}

/// Single-key / clickable action on an entry in `BackgroundModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackgroundActionKind {
    Pause,
    SwitchModel,
    Stop,
    Resume,
}

/// Unified view row for running/paused/frozen background shells and subagents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundItem {
    pub id: String,
    pub parent_id: Option<String>,
    pub depth: usize,
    pub label: String,
    pub status: String,
    pub model: String,
    pub effort: EffortLevelView,
    pub elapsed: String,
    pub detail: String,
    pub is_frozen: bool,
    pub is_bg_process: bool,
}

/// Boxed payload for `ActiveModal::BackgroundModal` to keep enum size small.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundModalState {
    pub items: Vec<BackgroundItem>,
    pub selected: usize,
    pub scroll: usize,
    pub max_concurrent: usize,
}

/// Self-contained effort level view enum (zero coupling to unmerged crates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffortLevelView {
    Low,
    Medium,
    High,
    #[default]
    XHigh,
    Max,
}

impl EffortLevelView {
    pub const ALL: &'static [EffortLevelView] = &[
        EffortLevelView::Low,
        EffortLevelView::Medium,
        EffortLevelView::High,
        EffortLevelView::XHigh,
        EffortLevelView::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Low => "Fastest responses, minimal reasoning",
            Self::Medium => "Balanced speed and reasoning (4k budget)",
            Self::High => "Thorough reasoning for complex tasks (10k budget)",
            Self::XHigh => "Deep extended thinking (20k budget)",
            Self::Max => "Maximum reasoning depth (32k budget)",
        }
    }

    pub fn budget_tokens(self) -> Option<u32> {
        match self {
            Self::Low => None,
            Self::Medium => Some(4_096),
            Self::High => Some(10_240),
            Self::XHigh => Some(20_480),
            Self::Max => Some(32_768),
        }
    }
}

impl fmt::Display for EffortLevelView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EffortLevelView {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" | "med" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "xhigh" | "x-high" => Ok(Self::XHigh),
            "max" => Ok(Self::Max),
            other => Err(format!("invalid effort level '{other}'")),
        }
    }
}

/// Self-contained permission mode view enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PermissionModeView {
    #[default]
    Manual,
    AcceptEdits,
    Auto,
    Plan,
    DontAsk,
    BypassPermissions,
}

impl PermissionModeView {
    pub const ALL: &'static [PermissionModeView] = &[
        PermissionModeView::Manual,
        PermissionModeView::AcceptEdits,
        PermissionModeView::Auto,
        PermissionModeView::Plan,
        PermissionModeView::DontAsk,
        PermissionModeView::BypassPermissions,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AcceptEdits => "acceptEdits",
            Self::Auto => "auto",
            Self::Plan => "plan",
            Self::DontAsk => "dontAsk",
            Self::BypassPermissions => "bypassPermissions",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Manual => "Prompt before running edits or shell commands",
            Self::AcceptEdits => "Auto-approve file edits, prompt on commands",
            Self::Auto => "Auto-approve safe actions, guard risky ones",
            Self::Plan => "Read-only planning mode, no edits executed",
            Self::DontAsk => "Deny anything not covered by allow rules",
            Self::BypassPermissions => "Skip all permission prompts (use with caution)",
        }
    }

    pub fn footer_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Manual => ("⏵", "manual approval"),
            Self::AcceptEdits => ("⏵⏵", "accept edits on"),
            Self::Auto => ("⏵⏵", "auto mode on"),
            Self::Plan => ("⏸", "plan mode on"),
            Self::DontAsk => ("⏵", "don't ask mode"),
            Self::BypassPermissions => ("⏵⏵", "bypass permissions on"),
        }
    }

    pub fn cycle_next(self) -> Self {
        let idx = Self::ALL.iter().position(|m| *m == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }
}

impl fmt::Display for PermissionModeView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PermissionModeView {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "manual" | "default" => Ok(Self::Manual),
            "acceptEdits" | "accept-edits" => Ok(Self::AcceptEdits),
            "auto" => Ok(Self::Auto),
            "plan" => Ok(Self::Plan),
            "dontAsk" | "dont-ask" => Ok(Self::DontAsk),
            "bypassPermissions" | "bypass-permissions" => Ok(Self::BypassPermissions),
            other => Err(format!("invalid permission mode '{other}'")),
        }
    }
}

/// Slash command entry shown in `/` autocomplete popup and `/help`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashItem {
    pub command: String,
    pub args: String,
    pub description: String,
    pub category: String,
}

impl SlashItem {
    pub fn new(
        command: impl Into<String>,
        args: impl Into<String>,
        description: impl Into<String>,
        category: impl Into<String>,
    ) -> Self {
        Self {
            command: command.into(),
            args: args.into(),
            description: description.into(),
            category: category.into(),
        }
    }
}

/// Model entry grouped by provider for the OpenCode-style `ModelPicker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderModelItem {
    pub provider: String,
    pub model_id: String,
    pub display_name: String,
    pub authenticated: bool,
    pub context_window: Option<String>,
    pub pricing: Option<String>,
    pub description: Option<String>,
}

impl ProviderModelItem {
    pub fn full_id(&self) -> String {
        format!("{}/{}", self.provider, self.model_id)
    }
}

/// Saved session entry for `ResumePicker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionItem {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub message_count: usize,
    pub updated_at: String,
    pub cwd: String,
    pub model: Option<String>,
}

/// Turn / file checkpoint entry for `RewindPicker`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointItem {
    pub id: String,
    pub turn_index: usize,
    pub label: String,
    pub timestamp: String,
    pub files_changed: Vec<String>,
    pub summary: String,
}

/// Context window breakdown row for `ContextModal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextStatItem {
    pub label: String,
    pub tokens: u64,
    pub kind: ContextStatKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextStatKind {
    System,
    ContextFiles,
    Messages,
    Thinking,
    Tools,
    Free,
}

/// Status dot style for `ListInspectorModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemStatus {
    #[default]
    None,
    Ok,
    Inactive,
    Warning,
    Error,
}

/// Key/value or list row used in `ListInspectorModal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValueItem {
    pub key: String,
    pub value: String,
    pub detail: Option<String>,
    pub status: ItemStatus,
}

impl KeyValueItem {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            detail: None,
            status: ItemStatus::None,
        }
    }

    pub fn with_status(mut self, status: ItemStatus) -> Self {
        self.status = status;
        self
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// Unified diff line types for inline tool cards and `DiffModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    FileHeader,
    HunkHeader,
    Context,
    Added,
    Removed,
}

/// Single unified diff line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
}

impl DiffLine {
    pub fn parse_unified(diff: &str) -> Vec<DiffLine> {
        diff.lines()
            .map(|line| {
                let kind = if line.starts_with("diff --git")
                    || line.starts_with("index ")
                    || line.starts_with("--- ")
                    || line.starts_with("+++ ")
                {
                    DiffLineKind::FileHeader
                } else if line.starts_with("@@") {
                    DiffLineKind::HunkHeader
                } else if line.starts_with('+') {
                    DiffLineKind::Added
                } else if line.starts_with('-') {
                    DiffLineKind::Removed
                } else {
                    DiffLineKind::Context
                };
                DiffLine {
                    kind,
                    text: line.to_string(),
                }
            })
            .collect()
    }
}

/// Status of a tool execution card in the transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolRunStatus {
    Running,
    #[default]
    Done,
    Error,
}

/// A single entry in the main conversation transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptEntry {
    User(String),
    Assistant(String),
    Thinking {
        text: String,
        collapsed: bool,
    },
    Tool {
        name: String,
        summary: String,
        output: Option<String>,
        status: ToolRunStatus,
        diff: Vec<DiffLine>,
    },
    System(String),
    Error(String),
}

/// Live permission rule lists for `PermissionsModal`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionRules {
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub ask: Vec<String>,
}

/// User decision for `PermissionPromptModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionChoice {
    AllowOnce,
    AllowSession,
    Deny,
}

/// Aggregated token/cost usage for `UsageModal` and footer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageStats {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
    pub turn_count: u64,
    pub context_limit: u64,
    pub context_used: u64,
}

impl UsageStats {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.cache_read_tokens + self.cache_write_tokens
    }

    pub fn context_percent(&self) -> u16 {
        if self.context_limit == 0 {
            0
        } else {
            ((self.context_used as f64 / self.context_limit as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u16
        }
    }
}

/// User-configurable UI settings editable via `ConfigModal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiConfig {
    pub theme: ThemeId,
    pub fast_mode: bool,
    pub focus_mode: bool,
    pub scroll_speed: u16,
    pub show_thinking: bool,
    pub output_style: OutputStyle,
    pub keybindings_preset: KeybindingsPreset,
    pub mouse_capture: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Kraut,
            fast_mode: false,
            focus_mode: false,
            scroll_speed: 3,
            show_thinking: true,
            output_style: OutputStyle::Default,
            keybindings_preset: KeybindingsPreset::Default,
            mouse_capture: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputStyle {
    #[default]
    Default,
    Concise,
    Explanatory,
    Learning,
}

impl OutputStyle {
    pub const ALL: &'static [OutputStyle] = &[
        OutputStyle::Default,
        OutputStyle::Concise,
        OutputStyle::Explanatory,
        OutputStyle::Learning,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Concise => "concise",
            Self::Explanatory => "explanatory",
            Self::Learning => "learning",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeybindingsPreset {
    #[default]
    Default,
    Vim,
    Emacs,
}

impl KeybindingsPreset {
    pub const ALL: &'static [KeybindingsPreset] = &[
        KeybindingsPreset::Default,
        KeybindingsPreset::Vim,
        KeybindingsPreset::Emacs,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Vim => "vim",
            Self::Emacs => "emacs",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Tab selection for `HelpModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelpTab {
    #[default]
    SlashCommands,
    Keybindings,
    CliFlags,
    Providers,
    Docs,
}

impl HelpTab {
    pub const ALL: &'static [HelpTab] = &[
        HelpTab::SlashCommands,
        HelpTab::Keybindings,
        HelpTab::CliFlags,
        HelpTab::Providers,
        HelpTab::Docs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SlashCommands => "Slash Commands",
            Self::Keybindings => "Keybindings",
            Self::CliFlags => "CLI Flags",
            Self::Providers => "Providers",
            Self::Docs => "Docs",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|x| *x == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Active screen/phase before or during the interactive session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenPhase {
    TrustDialog,
    SandboxConfig {
        policy: Box<SandboxPolicy>,
        selected: usize,
        editing: Option<(usize, String)>,
    },
    Main,
}

/// Tabs inside the live `/sandbox` modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxModalTab {
    Policy,
    Needs,
    Overlay,
}

impl SandboxModalTab {
    pub const ALL: &'static [SandboxModalTab] = &[
        SandboxModalTab::Policy,
        SandboxModalTab::Needs,
        SandboxModalTab::Overlay,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Policy => "Policy",
            Self::Needs => "Detected Needs",
            Self::Overlay => "Overlay",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Policy => Self::Needs,
            Self::Needs => Self::Overlay,
            Self::Overlay => Self::Policy,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Policy => Self::Overlay,
            Self::Needs => Self::Policy,
            Self::Overlay => Self::Needs,
        }
    }
}

pub(crate) const SANDBOX_ROW_SECRETS_STORE: usize = 10;
pub(crate) const SANDBOX_ROW_SECRETS_READ_ONLY: usize = 11;
pub(crate) const SANDBOX_ROW_CACHE_URL: usize = 12;
pub(crate) const SANDBOX_FIELD_COUNT: usize = 13;
pub(crate) const SANDBOX_CONFIG_ROW_COUNT: usize = 14;

pub(crate) fn format_network_access(access: &NetworkAccess) -> String {
    match access {
        NetworkAccess::Off => "Off".to_string(),
        NetworkAccess::AnyPublic => "AnyPublic".to_string(),
        NetworkAccess::Allowlist(list) if list.is_empty() => "Off".to_string(),
        NetworkAccess::Allowlist(list) => format!("Allowlist({})", list.join(", ")),
    }
}

pub(crate) fn sandbox_field_rows(policy: &SandboxPolicy) -> Vec<(&'static str, String, bool)> {
    let ports = if policy.open_ports.is_empty() {
        "none".to_string()
    } else {
        policy
            .open_ports
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let read_paths = if policy.read_paths.is_empty() {
        "cwd only".to_string()
    } else {
        policy
            .read_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let write_paths = if policy.write_paths.is_empty() {
        "overlay only".to_string()
    } else {
        policy
            .write_paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let env_vars = if policy.allowed_env.is_empty() {
        "none".to_string()
    } else {
        policy.allowed_env.join(", ")
    };
    let cpu = policy
        .cpu_limit_pct
        .map_or_else(|| "unlimited".to_string(), |v| format!("{v}%"));
    let mem = policy
        .memory_limit_mb
        .map_or_else(|| "unlimited".to_string(), |v| format!("{v} MB"));
    let timeout = policy
        .timeout_secs
        .map_or_else(|| "unlimited".to_string(), |v| format!("{v}s"));
    let azci_net = policy
        .azci_network
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("auto")
        .to_string();
    let secrets_store = policy
        .secrets_store
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && !s.eq_ignore_ascii_case("off") && !s.eq_ignore_ascii_case("none")
        })
        .unwrap_or("off")
        .to_string();
    let cache_url = policy
        .cache_url
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && !s.eq_ignore_ascii_case("off")
                && !s.eq_ignore_ascii_case("none")
                && *s != "0"
        })
        .unwrap_or("off")
        .to_string();

    vec![
        (
            "Overlay CWD writes",
            if policy.overlay_cwd { "on" } else { "off" }.to_string(),
            true,
        ),
        (
            "Network Read",
            format_network_access(&policy.network_read),
            true,
        ),
        (
            "Network Write",
            format_network_access(&policy.network_write),
            true,
        ),
        ("Open Ports", ports, false),
        ("Extra Read Paths", read_paths, false),
        ("Extra Write Paths", write_paths, false),
        ("Allowed Env Vars", env_vars, false),
        (
            "CPU / Memory / Timeout",
            format!("{cpu} · {mem} · {timeout}"),
            false,
        ),
        (
            "Prefer WASIX runtime",
            if policy.prefer_wasix { "on" } else { "off" }.to_string(),
            true,
        ),
        ("Default azci network", azci_net, false),
        ("Secrets Store", secrets_store, false),
        (
            "Secrets Read-Only",
            if policy.secrets_read_only {
                "on"
            } else {
                "off"
            }
            .to_string(),
            true,
        ),
        ("Build Cache", cache_url, false),
    ]
}

pub(crate) fn sandbox_field_edit_seed(policy: &SandboxPolicy, row: usize) -> Option<String> {
    let net_seed = |access: &NetworkAccess| match access {
        NetworkAccess::Off => String::new(),
        NetworkAccess::AnyPublic => "anyPublic".to_string(),
        NetworkAccess::Allowlist(list) => list.join(", "),
    };
    match row {
        1 => Some(net_seed(&policy.network_read)),
        2 => Some(net_seed(&policy.network_write)),
        3 => Some(
            policy
                .open_ports
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        4 => Some(
            policy
                .read_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        5 => Some(
            policy
                .write_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        6 => Some(policy.allowed_env.join(", ")),
        7 => Some(format!(
            "{}, {}, {}",
            policy
                .cpu_limit_pct
                .map_or_else(|| "none".to_string(), |v| v.to_string()),
            policy
                .memory_limit_mb
                .map_or_else(|| "none".to_string(), |v| v.to_string()),
            policy
                .timeout_secs
                .map_or_else(|| "none".to_string(), |v| v.to_string()),
        )),
        9 => Some(policy.azci_network.clone().unwrap_or_default()),
        SANDBOX_ROW_SECRETS_STORE => Some(policy.secrets_store.clone().unwrap_or_default()),
        SANDBOX_ROW_CACHE_URL => Some(policy.cache_url.clone().unwrap_or_default()),
        _ => None,
    }
}

pub(crate) fn toggle_sandbox_field(policy: &mut SandboxPolicy, row: usize) -> bool {
    let cycle_net = |access: &mut NetworkAccess| {
        *access = match access {
            NetworkAccess::Off => NetworkAccess::AnyPublic,
            NetworkAccess::AnyPublic => NetworkAccess::Off,
            NetworkAccess::Allowlist(_) => NetworkAccess::AnyPublic,
        };
    };
    match row {
        0 => {
            policy.overlay_cwd = !policy.overlay_cwd;
            true
        }
        1 => {
            cycle_net(&mut policy.network_read);
            true
        }
        2 => {
            cycle_net(&mut policy.network_write);
            true
        }
        8 => {
            policy.prefer_wasix = !policy.prefer_wasix;
            true
        }
        SANDBOX_ROW_SECRETS_READ_ONLY => {
            policy.secrets_read_only = !policy.secrets_read_only;
            true
        }
        _ => false,
    }
}

fn parse_network_access_input(raw: &str) -> NetworkAccess {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("none")
    {
        return NetworkAccess::Off;
    }
    if trimmed.eq_ignore_ascii_case("any")
        || trimmed.eq_ignore_ascii_case("anypublic")
        || trimmed.eq_ignore_ascii_case("any-public")
        || trimmed == "*"
    {
        return NetworkAccess::AnyPublic;
    }
    let mut hosts = Vec::new();
    for part in trimmed.split(',') {
        let host = part.trim().to_ascii_lowercase();
        if !host.is_empty() && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    if hosts.is_empty() {
        NetworkAccess::Off
    } else {
        NetworkAccess::Allowlist(hosts)
    }
}

fn parse_optional_u64(raw: &str) -> Result<Option<u64>, ()> {
    let t = raw.trim();
    if t.is_empty()
        || t.eq_ignore_ascii_case("none")
        || t.eq_ignore_ascii_case("unlimited")
        || t == "-"
    {
        return Ok(None);
    }
    let stripped = t
        .trim_end_matches("MB")
        .trim_end_matches("mb")
        .trim_end_matches('s')
        .trim_end_matches('%')
        .trim();
    stripped.parse::<u64>().map(Some).map_err(|_| ())
}

pub(crate) fn apply_sandbox_edit(
    policy: &mut SandboxPolicy,
    row: usize,
    raw: &str,
) -> Option<String> {
    match row {
        1 => {
            policy.network_read = parse_network_access_input(raw);
            None
        }
        2 => {
            policy.network_write = parse_network_access_input(raw);
            None
        }
        3 => {
            let mut ports = Vec::new();
            let mut skipped = Vec::new();
            for part in raw.split(',') {
                let t = part.trim();
                if t.is_empty() || t.eq_ignore_ascii_case("none") {
                    continue;
                }
                match t.parse::<u16>() {
                    Ok(port) if port > 0 => {
                        if !ports.contains(&port) {
                            ports.push(port);
                        }
                    }
                    _ => skipped.push(t.to_string()),
                }
            }
            ports.sort_unstable();
            policy.open_ports = ports;
            (!skipped.is_empty())
                .then(|| format!("Skipped invalid port(s): {}", skipped.join(", ")))
        }
        4 => {
            let mut paths = Vec::new();
            for part in raw.split(',') {
                let t = part.trim();
                if !t.is_empty() && !t.eq_ignore_ascii_case("cwd only") {
                    let p = PathBuf::from(t);
                    if !paths.contains(&p) {
                        paths.push(p);
                    }
                }
            }
            policy.read_paths = paths;
            None
        }
        5 => {
            let mut paths = Vec::new();
            for part in raw.split(',') {
                let t = part.trim();
                if !t.is_empty() && !t.eq_ignore_ascii_case("overlay only") {
                    let p = PathBuf::from(t);
                    if !paths.contains(&p) {
                        paths.push(p);
                    }
                }
            }
            policy.write_paths = paths;
            None
        }
        6 => {
            let mut vars = Vec::new();
            for part in raw.split(',') {
                let t = part.trim().trim_start_matches('$');
                if !t.is_empty() && !t.eq_ignore_ascii_case("none") {
                    let s = t.to_string();
                    if !vars.contains(&s) {
                        vars.push(s);
                    }
                }
            }
            policy.allowed_env = vars;
            None
        }
        7 => {
            let parts: Vec<&str> = raw.split(',').collect();
            let mut skipped = Vec::new();
            if let Some(cpu_raw) = parts.first() {
                match parse_optional_u64(cpu_raw) {
                    Ok(Some(v)) => match u32::try_from(v) {
                        Ok(pct) => policy.cpu_limit_pct = Some(pct),
                        Err(_) => skipped.push(cpu_raw.trim().to_string()),
                    },
                    Ok(None) => policy.cpu_limit_pct = None,
                    Err(()) => skipped.push(cpu_raw.trim().to_string()),
                }
            }
            if let Some(mem_raw) = parts.get(1) {
                match parse_optional_u64(mem_raw) {
                    Ok(v) => policy.memory_limit_mb = v,
                    Err(()) => skipped.push(mem_raw.trim().to_string()),
                }
            }
            if let Some(timeout_raw) = parts.get(2) {
                match parse_optional_u64(timeout_raw) {
                    Ok(v) => policy.timeout_secs = v,
                    Err(()) => skipped.push(timeout_raw.trim().to_string()),
                }
            }
            (!skipped.is_empty())
                .then(|| format!("Skipped invalid limit(s): {}", skipped.join(", ")))
        }
        9 => {
            let t = raw.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("auto") || t.eq_ignore_ascii_case("none") {
                policy.azci_network = None;
            } else {
                policy.azci_network = Some(t.to_string());
            }
            None
        }
        SANDBOX_ROW_SECRETS_STORE => {
            let t = raw.trim();
            if t.is_empty() || t.eq_ignore_ascii_case("off") || t.eq_ignore_ascii_case("none") {
                policy.secrets_store = None;
            } else {
                policy.secrets_store = Some(t.to_string());
            }
            None
        }
        SANDBOX_ROW_CACHE_URL => {
            let t = raw.trim();
            if t.is_empty()
                || t.eq_ignore_ascii_case("off")
                || t.eq_ignore_ascii_case("none")
                || t == "0"
            {
                policy.cache_url = None;
            } else if t.eq_ignore_ascii_case("default") {
                policy.cache_url = Some(kraut_core::sandbox::DEFAULT_CACHE_URL.to_string());
            } else if t.starts_with("https://") || t.starts_with("http://") {
                policy.cache_url = Some(t.to_string());
            } else {
                policy.cache_url = Some(format!("https://{t}"));
            }
            None
        }
        _ => None,
    }
}

/// State for the initial folder trust dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustScreenState {
    pub folder_path: String,
    pub learn_more_url: String,
    /// `0` = No, exit (safe default); `1` = Yes, I trust this folder
    pub selected: usize,
}

impl TrustScreenState {
    pub fn new(folder_path: impl Into<String>) -> Self {
        Self {
            folder_path: folder_path.into(),
            learn_more_url: "https://krautcode.app/docs/permissions".to_string(),
            selected: 0,
        }
    }

    pub fn with_learn_more_url(mut self, url: impl Into<String>) -> Self {
        self.learn_more_url = url.into();
        self
    }

    pub fn is_trusted_selected(&self) -> bool {
        self.selected == 1
    }
}

/// Pending permission request shown in `PermissionPromptModal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionPromptState {
    pub id: String,
    pub tool_name: String,
    pub summary: String,
    pub diff: Vec<DiffLine>,
    /// 0 = Allow once, 1 = Allow always for session, 2 = Deny
    pub selected: usize,
}

/// Classification of API errors so the recovery modal highlights the right action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiErrorKind {
    Auth,
    RateLimit,
    Billing,
    ProviderError,
}

impl ApiErrorKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Auth => "Authentication / API Key Required",
            Self::RateLimit => "Rate Limit / Quota Reached",
            Self::Billing => "Billing / Credits Required",
            Self::ProviderError => "API Error",
        }
    }

    pub fn classify(message: &str) -> Self {
        let lower = message.to_ascii_lowercase();
        if lower.contains("401")
            || lower.contains("403")
            || lower.contains("unauthorized")
            || lower.contains("invalid x-api-key")
            || lower.contains("invalid api key")
            || lower.contains("missing api key")
            || lower.contains("no api key")
            || lower.contains("not configured")
            || lower.contains("authentication")
            || lower.contains("api_key")
        {
            Self::Auth
        } else if lower.contains("429")
            || lower.contains("rate limit")
            || lower.contains("rate_limit")
            || lower.contains("too many requests")
            || lower.contains("overloaded")
            || lower.contains("529")
            || lower.contains("quota")
        {
            Self::RateLimit
        } else if lower.contains("402")
            || lower.contains("credit")
            || lower.contains("billing")
            || lower.contains("insufficient")
            || lower.contains("payment")
            || lower.contains("budget")
        {
            Self::Billing
        } else {
            Self::ProviderError
        }
    }
}

/// Row displayed in the interactive `/archive` modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRow {
    pub id: String,
    pub source_label: String,
    pub title: String,
    pub modified_date: String,
    pub size_bytes: u64,
    pub size_label: String,
    pub pct_share: u8,
    pub selected_for_archive: bool,
}

/// Snapshot rendered by `/overview` (boxed inside [`ActiveModal::OverviewModal`] to keep enum size small).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OverviewData {
    pub total_sessions: usize,
    pub total_disk_label: String,
    /// `(source_label, session_count, formatted_size)`
    pub sessions_by_source: Vec<(String, usize, String)>,
    pub today_spend: String,
    pub week_spend: String,
    pub month_spend: String,
    pub all_time_spend: String,
    pub total_turns: u64,
    pub retro_sessions_scanned: usize,
    pub retro_findings_count: usize,
    pub retro_savings: String,
    pub sandbox_mode: String,
    pub sandbox_overlay: String,
    pub sandbox_secrets: String,
    pub sandbox_cache: String,
    pub pending_access_needs: usize,
    pub mascot_enabled: bool,
    /// `(display_id, status, detail)`
    pub bg_agents: Vec<(String, String, String)>,
    /// `(id, label, message_count, frozen_at)`
    pub frozen_snapshots: Vec<(String, String, usize, String)>,
}

/// All interactive modal/overlay screens supported by `modals.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    ApiErrorModal {
        kind: ApiErrorKind,
        provider: String,
        message: String,
        warnings: Vec<String>,
        selected: usize,
        key_input: String,
        entering_key: bool,
    },
    SearchPaymentsModal {
        provider: String,
        brave_key_status: String,
        x402_enabled: bool,
        cdp_url: String,
        rag_adapter_count: usize,
        selected: usize,
    },
    OverviewModal {
        data: Box<OverviewData>,
        scroll: usize,
    },
    ArchiveModal {
        rows: Vec<ArchiveRow>,
        selected: usize,
        scroll: usize,
        date_from: String,
        date_to: String,
        /// `Some(0)` = editing `date_from`, `Some(1)` = editing `date_to`.
        editing_date: Option<u8>,
        /// `(done, total, detail)` progress indicator shown while archiving.
        progress: Option<(usize, usize, String)>,
        status: Option<String>,
    },
    KevOptInModal {
        selected: usize,
        status: Option<String>,
    },
    ModelPicker {
        filter: String,
        selected: usize,
        scroll: usize,
    },
    EffortPicker {
        selected: usize,
    },
    PermissionsModal {
        /// 0 = Modes, 1 = Rules
        tab: usize,
        selected: usize,
        scroll: usize,
    },
    ResumePicker {
        filter: String,
        selected: usize,
        scroll: usize,
    },
    ContextModal {
        scroll: usize,
    },
    DiffModal {
        title: String,
        lines: Vec<DiffLine>,
        scroll: usize,
    },
    RewindPicker {
        selected: usize,
        scroll: usize,
    },
    ConfigModal {
        selected: usize,
    },
    ThemePicker {
        selected: usize,
        original_theme: ThemeId,
    },
    HelpModal {
        tab: HelpTab,
        scroll: usize,
    },
    UsageModal,
    AboutModal,
    QrPairingModal {
        offer_text: String,
        sas_code: String,
        alpn: String,
        qr_lines: Vec<String>,
        status: String,
    },
    ListInspectorModal {
        title: String,
        subtitle: Option<String>,
        items: Vec<KeyValueItem>,
        filter: String,
        selected: usize,
        scroll: usize,
    },
    PermissionPromptModal(PermissionPromptState),
    BtwOverlay {
        question: String,
        answer: String,
        streaming: bool,
        submitted: bool,
    },
    SandboxModal {
        tab: SandboxModalTab,
        selected: usize,
        policy: SandboxPolicy,
        editing: Option<(usize, String)>,
        needs: Vec<AccessNeed>,
        overlay_files: Vec<String>,
    },
    RunNetworkModal {
        target: String,
        options: Vec<String>,
        selected: usize,
    },
    AzciActionModal {
        kind: AzciActionKind,
        message: String,
        url: Option<String>,
        options: Vec<String>,
        selected: usize,
        retry_target: String,
        is_ci: bool,
        network: Option<String>,
    },
    BackgroundModal(Box<BackgroundModalState>),
    ExitConfirmModal {
        items: Vec<BackgroundItem>,
        selected: usize,
    },
}

/// Commands emitted by the TUI to the host application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiCommand {
    TrustConfirmed,
    TrustDeclined,
    SubmitPrompt(String),
    SubmitSlash {
        command: String,
        args: String,
    },
    InterruptTurn,
    SelectModel {
        provider: String,
        model: String,
    },
    SelectEffort(EffortLevelView),
    SetPermissionMode(PermissionModeView),
    SelectTheme(ThemeId),
    ResumeSession(String),
    RewindCheckpoint(String),
    PermissionDecision {
        id: String,
        choice: PermissionChoice,
    },
    SubmitBtw(String),
    BranchBtw {
        question: String,
        answer: String,
        switch: bool,
    },
    SaveApiKey {
        provider: String,
        key: String,
    },
    SelectSearchProvider(String),
    ArchiveSessions(Vec<String>),
    KevOptInDecision {
        download: bool,
        remember: bool,
    },
    ConfigChanged(UiConfig),
    ConfirmSandboxPolicy(SandboxPolicy),
    UpdateSandboxPolicy {
        policy: SandboxPolicy,
        persist: bool,
    },
    ResolveAccessNeed {
        id: u64,
        allow: bool,
        persist: bool,
    },
    ConfirmRunNetwork {
        target: String,
        network: String,
    },
    OpenSandboxPermissions,
    AzciActionChoice {
        kind: AzciActionKind,
        index: usize,
        url: Option<String>,
        retry_target: String,
        is_ci: bool,
        network: Option<String>,
    },
    OpenBackgroundManager,
    BackgroundPause(String),
    BackgroundStop(String),
    BackgroundResume(String),
    BackgroundCycleModel {
        id: String,
        model: Option<String>,
        effort: Option<EffortLevelView>,
    },
    SetMaxConcurrentSubagents(usize),
    PasteClipboardImage,
    Quit,
    QuitStopBackground,
}

/// Events pushed by the host/agent runtime into the TUI.
#[derive(Debug, Clone, PartialEq)]
pub enum TuiEvent {
    AppendEntry(TranscriptEntry),
    StreamTextDelta(String),
    StreamThinkingDelta(String),
    UpdateLastTool {
        output: Option<String>,
        status: ToolRunStatus,
        diff: Vec<DiffLine>,
    },
    SetBusy(bool),
    SetStatus(Option<String>),
    SetModel {
        display_name: String,
        provider: String,
    },
    SetEffort(EffortLevelView),
    SetMode(PermissionModeView),
    SetTheme(ThemeId),
    SetFocusMode(bool),
    SetShowMascot(bool),
    SetFastMode(bool),
    SetScrollSpeed(u16),
    SetOutputStyle(OutputStyle),
    SetUsage(UsageStats),
    SetUsageSummary(kraut_core::UsageSummary),
    SetContextStats(Vec<ContextStatItem>),
    SetDiff {
        title: String,
        lines: Vec<DiffLine>,
    },
    SetSessions(Vec<SessionItem>),
    SetCheckpoints(Vec<CheckpointItem>),
    SetModels(Vec<ProviderModelItem>),
    SetSlashCommands(Vec<SlashItem>),
    SetPermissionRules(PermissionRules),
    OpenPermissionPrompt(PermissionPromptState),
    OpenInspector {
        title: String,
        subtitle: Option<String>,
        items: Vec<KeyValueItem>,
    },
    OpenModal(ActiveModal),
    SetBtwResponse {
        answer: Option<String>,
        streaming: bool,
    },
    AppendBtwDelta(String),
    SetArchiveStatus {
        message: String,
    },
    SetArchiveProgress {
        done: usize,
        total: usize,
        message: String,
    },
    SetSessionId(String),
    OpenSandboxModal {
        policy: SandboxPolicy,
        needs: Vec<AccessNeed>,
        overlay_files: Vec<String>,
        tab: SandboxModalTab,
        selected: usize,
        secrets_stores: Vec<String>,
    },
    SyncAccessNeeds {
        policy: SandboxPolicy,
        needs: Vec<AccessNeed>,
        overlay_files: Vec<String>,
        auto_prompt: bool,
    },
    SetSandboxPolicy(SandboxPolicy),
    SetDetectedSecretsStores(Vec<String>),
    OpenRunNetworkModal {
        target: String,
        options: Vec<String>,
    },
    SetPendingAccessNeeds(usize),
    SetBackgroundItems(Vec<BackgroundItem>),
    OpenBackgroundModal {
        items: Vec<BackgroundItem>,
        max_concurrent: usize,
    },
    SetMaxConcurrentSubagents(usize),
    SetPendingErrorForDismiss(Option<String>),
    InsertPromptText(String),
    ClearTranscript,
    Quit,
}

/// Optional synchronous callback interface for non-channel hosts.
pub trait TuiCallback: Send {
    fn on_command(&mut self, cmd: TuiCommand);
}

/// Exit reason returned by `run_tui_v2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiExit {
    Quit,
    TrustDeclined,
    ChannelClosed,
}

/// Complete state of the Kraut Code v2 TUI.
#[derive(Debug, Clone)]
pub struct TuiState {
    pub phase: ScreenPhase,
    pub trust: TrustScreenState,

    // Header / session identity
    pub app_name: String,
    pub app_version: String,
    pub model_name: String,
    pub provider_name: String,
    pub cwd_display: String,
    pub session_id: String,

    // Mode & effort & config
    pub effort: EffortLevelView,
    pub mode: PermissionModeView,
    pub config: UiConfig,
    pub show_mascot: bool,

    // Transcript & scroll
    pub entries: Vec<TranscriptEntry>,
    pub scroll: usize,
    pub auto_scroll: bool,
    pub total_rendered_lines: usize,
    pub last_viewport_height: usize,
    pub tools_expanded: bool,
    pub expanded_tools: std::collections::HashSet<usize>,
    /// Viewport row hitboxes `(y_start, y_end, entry_idx)` for click-to-expand tool headers.
    pub tool_hitboxes: Vec<(u16, u16, usize)>,
    /// Lightweight hit-region table cleared and repopulated on every render.
    pub click_regions: Vec<ClickRegion>,
    /// Bounds `(x, y, w, h)` of the currently rendered modal for outside-click dismissal.
    pub modal_rect: Option<(u16, u16, u16, u16)>,
    /// Currently hovered click target (updated on `MouseEventKind::Moved`).
    pub hovered_target: Option<ClickTarget>,

    // Prompt input & history
    pub input: String,
    pub cursor_pos: usize, // byte offset (always on char boundary)
    /// Optional selection anchor as a UTF-8 char index into `input`.
    pub input_selection_anchor: Option<usize>,
    pub editor: ratatui_textarea::TextArea<'static>,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    pub draft_before_history: String,

    // Slash autocomplete state
    pub slash_commands: Vec<SlashItem>,
    pub slash_selected: usize,
    pub slash_dismissed: bool,

    // Data sources for interactive modals
    pub models: Vec<ProviderModelItem>,
    pub sessions: Vec<SessionItem>,
    pub checkpoints: Vec<CheckpointItem>,
    pub context_stats: Vec<ContextStatItem>,
    pub permission_rules: PermissionRules,
    pub latest_diff_title: String,
    pub latest_diff: Vec<DiffLine>,
    pub usage: UsageStats,
    pub usage_summary: kraut_core::UsageSummary,
    pub usage_scroll: usize,
    pub help_doc_idx: usize,
    pub cli_flags_help: Vec<KeyValueItem>,
    pub providers_help: Vec<KeyValueItem>,

    // Runtime UI state
    pub active_modal: Option<ActiveModal>,
    pub busy: bool,
    pub turn_started_at: Option<std::time::Instant>,
    pub timing_verb_idx: usize,
    pub pending_error_for_dismiss: Option<String>,
    pub background_items: Vec<BackgroundItem>,
    pub max_concurrent_subagents: usize,
    pub clipboard_has_image: bool,
    pub last_clipboard_check: Option<std::time::Instant>,
    pub status_message: Option<String>,
    pub sandbox_policy: SandboxPolicy,
    pub detected_secrets_stores: Vec<String>,
    pub pending_access_needs: usize,
    pub last_prompted_need_id: u64,
    pub tick: usize,
    pub quit_exit: Option<TuiExit>,
    pub should_quit: bool,
    pub last_ctrl_c_at: Option<std::time::Instant>,
}

impl TuiState {
    pub fn new(
        cwd_full: impl Into<String>,
        cwd_display: impl Into<String>,
        model_name: impl Into<String>,
        provider_name: impl Into<String>,
        show_trust_dialog: bool,
    ) -> Self {
        let cwd_full_s = cwd_full.into();
        let cwd_display_s = cwd_display.into();
        let sandbox_policy = SandboxPolicy::locked_for_cwd(std::path::Path::new(&cwd_full_s));
        Self {
            phase: if show_trust_dialog {
                ScreenPhase::TrustDialog
            } else {
                ScreenPhase::Main
            },
            trust: TrustScreenState::new(cwd_full_s),
            app_name: "Kraut Code".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            model_name: model_name.into(),
            provider_name: provider_name.into(),
            cwd_display: cwd_display_s,
            session_id: "new-session".to_string(),
            effort: EffortLevelView::XHigh,
            mode: PermissionModeView::Manual,
            config: UiConfig {
                theme: if crate::tui_v2::theme::detect_terminal_is_light() {
                    ThemeId::Light
                } else {
                    ThemeId::Kraut
                },
                ..UiConfig::default()
            },
            show_mascot: false,
            entries: Vec::new(),
            scroll: 0,
            auto_scroll: true,
            total_rendered_lines: 0,
            last_viewport_height: 16,
            tools_expanded: false,
            expanded_tools: std::collections::HashSet::new(),
            tool_hitboxes: Vec::new(),
            click_regions: Vec::new(),
            modal_rect: None,
            hovered_target: None,
            input: String::new(),
            cursor_pos: 0,
            input_selection_anchor: None,
            editor: new_prompt_editor(),
            history: Vec::new(),
            history_idx: None,
            draft_before_history: String::new(),
            slash_commands: default_slash_commands(),
            slash_selected: 0,
            slash_dismissed: false,
            models: Vec::new(),
            sessions: Vec::new(),
            checkpoints: Vec::new(),
            context_stats: Vec::new(),
            permission_rules: PermissionRules::default(),
            latest_diff_title: "Working Tree Diff".to_string(),
            latest_diff: Vec::new(),
            usage: UsageStats::default(),
            usage_summary: kraut_core::UsageSummary::default(),
            usage_scroll: 0,
            help_doc_idx: 0,
            cli_flags_help: default_cli_flags_help(),
            providers_help: default_providers_help(),
            active_modal: None,
            busy: false,
            turn_started_at: None,
            timing_verb_idx: 0,
            pending_error_for_dismiss: None,
            background_items: Vec::new(),
            max_concurrent_subagents: kraut_core::default_max_concurrent_subagents(),
            clipboard_has_image: false,
            last_clipboard_check: None,
            status_message: None,
            sandbox_policy,
            detected_secrets_stores: Vec::new(),
            pending_access_needs: 0,
            last_prompted_need_id: 0,
            tick: 0,
            quit_exit: None,
            should_quit: false,
            last_ctrl_c_at: None,
        }
    }

    pub fn theme(&self) -> Theme {
        self.config.theme.palette()
    }

    pub fn is_tool_expanded(&self, entry_idx: usize) -> bool {
        self.tools_expanded ^ self.expanded_tools.contains(&entry_idx)
    }

    pub fn push_click_region(
        &mut self,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        target: ClickTarget,
    ) {
        if width > 0 && height > 0 {
            self.click_regions.push(ClickRegion {
                x,
                y,
                width,
                height,
                target,
            });
        }
    }

    pub fn active_background_count(&self) -> usize {
        self.background_items
            .iter()
            .filter(|b| b.status != "exited")
            .count()
    }

    pub fn running_background_items(&self) -> Vec<BackgroundItem> {
        self.background_items
            .iter()
            .filter(|b| b.status == "running")
            .cloned()
            .collect()
    }

    pub fn latest_user_prompt(&self) -> Option<&str> {
        self.entries.iter().rev().find_map(|e| match e {
            TranscriptEntry::User(s) => Some(s.as_str()),
            _ => None,
        })
    }

    pub fn dismiss_api_error_pending(&mut self) {
        if let Some(line) = self.pending_error_for_dismiss.take() {
            self.entries.push(TranscriptEntry::Error(line));
        }
    }

    /// Returns slash commands matching the current prompt input when it starts with `/`.
    /// Empty slice if input doesn't start with `/`, contains whitespace after the command token,
    /// or user dismissed the popup.
    pub fn filtered_slash_commands(&self) -> Vec<&SlashItem> {
        if self.slash_dismissed || self.active_modal.is_some() {
            return Vec::new();
        }
        let trimmed = self.input.as_str();
        if !trimmed.starts_with('/') {
            return Vec::new();
        }
        // Hide popup once user has typed a space (editing arguments).
        if trimmed.contains(char::is_whitespace) {
            return Vec::new();
        }
        let query = trimmed[1..].to_ascii_lowercase();
        let mut exact_or_prefix = Vec::new();
        let mut contains = Vec::new();
        for item in &self.slash_commands {
            let cmd = item.command.trim_start_matches('/').to_ascii_lowercase();
            if query.is_empty() || cmd.starts_with(&query) {
                exact_or_prefix.push(item);
            } else if cmd.contains(&query) || item.description.to_ascii_lowercase().contains(&query)
            {
                contains.push(item);
            }
        }
        exact_or_prefix.extend(contains);
        exact_or_prefix
    }

    pub fn is_slash_popup_open(&self) -> bool {
        !self.filtered_slash_commands().is_empty()
    }

    pub fn filtered_models(&self, filter: &str) -> Vec<&ProviderModelItem> {
        let q = filter.trim().to_ascii_lowercase();
        self.models
            .iter()
            .filter(|m| {
                if q.is_empty() {
                    return true;
                }
                m.provider.to_ascii_lowercase().contains(&q)
                    || m.model_id.to_ascii_lowercase().contains(&q)
                    || m.display_name.to_ascii_lowercase().contains(&q)
                    || m.full_id().to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn filtered_sessions(&self, filter: &str) -> Vec<&SessionItem> {
        let q = filter.trim().to_ascii_lowercase();
        self.sessions
            .iter()
            .filter(|s| {
                if q.is_empty() {
                    return true;
                }
                s.title.to_ascii_lowercase().contains(&q)
                    || s.preview.to_ascii_lowercase().contains(&q)
                    || s.id.to_ascii_lowercase().contains(&q)
                    || s.cwd.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Current cursor position expressed as a UTF-8 char index into `self.input`.
    pub fn input_cursor_chars(&self) -> usize {
        char_idx_at_byte(&self.input, self.cursor_pos)
    }

    /// Ordered active selection range `(start_char, end_char)`, if non-empty.
    pub fn selection_char_range(&self) -> Option<(usize, usize)> {
        let anchor = self.input_selection_anchor?;
        let total = char_count(&self.input);
        let a = anchor.min(total);
        let c = self.input_cursor_chars().min(total);
        if a == c {
            None
        } else if a < c {
            Some((a, c))
        } else {
            Some((c, a))
        }
    }

    /// Ordered active selection range `(start_byte, end_byte)`, if non-empty.
    pub fn selection_byte_range(&self) -> Option<(usize, usize)> {
        let (sc, ec) = self.selection_char_range()?;
        Some((
            byte_idx_at_char(&self.input, sc),
            byte_idx_at_char(&self.input, ec),
        ))
    }

    /// Rebuilds `self.editor` to mirror `self.input`, `self.cursor_pos`, and `self.input_selection_anchor`.
    pub fn sync_editor(&mut self) {
        let mut lines: Vec<String> = self.input.split('\n').map(String::from).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let mut editor = ratatui_textarea::TextArea::new(lines);
        editor.set_wrap_mode(ratatui_textarea::WrapMode::WordOrGlyph);
        editor.set_cursor_line_style(ratatui::style::Style::default());
        let cur_pos = clamp_char_boundary(&self.input, self.cursor_pos);
        let (cur_row, cur_col) = byte_offset_to_row_col(&self.input, cur_pos);
        if let Some(anchor_chars) = self.input_selection_anchor {
            let anchor_bytes = byte_idx_at_char(&self.input, anchor_chars);
            if anchor_bytes != cur_pos {
                let (anc_row, anc_col) = byte_offset_to_row_col(&self.input, anchor_bytes);
                editor.move_cursor(ratatui_textarea::CursorMove::Jump(anc_row, anc_col));
                editor.start_selection();
                editor.move_cursor(ratatui_textarea::CursorMove::Jump(cur_row, cur_col));
            } else {
                editor.cancel_selection();
                editor.move_cursor(ratatui_textarea::CursorMove::Jump(cur_row, cur_col));
            }
        } else {
            editor.cancel_selection();
            editor.move_cursor(ratatui_textarea::CursorMove::Jump(cur_row, cur_col));
        }
        self.editor = editor;
    }

    pub fn clear_selection(&mut self) {
        self.input_selection_anchor = None;
        self.sync_editor();
    }

    /// Deletes the active selection if non-empty, leaving the cursor at selection start.
    pub fn delete_selection(&mut self) -> bool {
        let Some((sb, eb)) = self.selection_byte_range() else {
            let had_anchor = self.input_selection_anchor.take().is_some();
            if had_anchor {
                self.sync_editor();
            }
            return false;
        };
        if sb < eb && eb <= self.input.len() {
            self.input.drain(sb..eb);
            self.cursor_pos = sb;
            self.input_selection_anchor = None;
            self.slash_dismissed = false;
            self.slash_selected = 0;
            self.sync_editor();
            true
        } else {
            self.input_selection_anchor = None;
            self.sync_editor();
            false
        }
    }

    /// Selects all text in the prompt input.
    pub fn select_all_input(&mut self) {
        if self.input.is_empty() {
            self.cursor_pos = 0;
            self.input_selection_anchor = None;
        } else {
            self.input_selection_anchor = Some(0);
            self.cursor_pos = self.input.len();
        }
        self.sync_editor();
    }

    /// Replaces the active selection (or inserts at cursor) with `text`.
    pub fn replace_selection_or_insert_str(&mut self, text: &str) {
        let _ = self.delete_selection();
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        self.input.insert_str(pos, text);
        self.cursor_pos = pos + text.len();
        self.slash_dismissed = false;
        self.slash_selected = 0;
        self.sync_editor();
    }

    /// Insert a character at `self.cursor_pos`, replacing any active selection.
    pub fn insert_char(&mut self, c: char) {
        let _ = self.delete_selection();
        self.cursor_pos = clamp_char_boundary(&self.input, self.cursor_pos);
        self.input.insert(self.cursor_pos, c);
        self.cursor_pos += c.len_utf8();
        self.slash_dismissed = false;
        self.slash_selected = 0;
        self.sync_editor();
    }

    /// Delete the active selection, or the character immediately before `self.cursor_pos`.
    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        if pos == 0 {
            self.cursor_pos = 0;
            self.sync_editor();
            return;
        }
        let prev = prev_char_boundary(&self.input, pos);
        self.input.drain(prev..pos);
        self.cursor_pos = prev;
        self.slash_dismissed = false;
        self.slash_selected = 0;
        self.sync_editor();
    }

    /// Delete the active selection, or the character immediately at `self.cursor_pos`.
    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        if pos >= self.input.len() {
            self.cursor_pos = self.input.len();
            self.sync_editor();
            return;
        }
        let next = next_char_boundary(&self.input, pos);
        self.input.drain(pos..next);
        self.cursor_pos = pos;
        self.slash_selected = 0;
        self.sync_editor();
    }

    pub fn move_cursor_left(&mut self) {
        if let Some((sb, _)) = self.selection_byte_range() {
            self.cursor_pos = sb;
            self.input_selection_anchor = None;
            self.sync_editor();
            return;
        }
        self.input_selection_anchor = None;
        self.cursor_pos = prev_char_boundary(&self.input, self.cursor_pos);
        self.sync_editor();
    }

    pub fn move_cursor_right(&mut self) {
        if let Some((_, eb)) = self.selection_byte_range() {
            self.cursor_pos = eb;
            self.input_selection_anchor = None;
            self.sync_editor();
            return;
        }
        self.input_selection_anchor = None;
        self.cursor_pos = next_char_boundary(&self.input, self.cursor_pos);
        self.sync_editor();
    }

    pub fn move_cursor_home(&mut self) {
        self.input_selection_anchor = None;
        self.cursor_pos = 0;
        self.sync_editor();
    }

    pub fn move_cursor_end(&mut self) {
        self.input_selection_anchor = None;
        self.cursor_pos = self.input.len();
        self.sync_editor();
    }

    pub fn move_cursor_word_left(&mut self) {
        self.input_selection_anchor = None;
        self.cursor_pos = prev_word_boundary(&self.input, self.cursor_pos);
        self.sync_editor();
    }

    pub fn move_cursor_word_right(&mut self) {
        self.input_selection_anchor = None;
        self.cursor_pos = next_word_boundary(&self.input, self.cursor_pos);
        self.sync_editor();
    }

    fn ensure_selection_anchor(&mut self) {
        if self.input_selection_anchor.is_none() {
            self.input_selection_anchor = Some(self.input_cursor_chars());
        }
    }

    fn normalize_selection_after_move(&mut self) {
        if self.input_selection_anchor == Some(self.input_cursor_chars()) {
            self.input_selection_anchor = None;
        }
    }

    pub fn extend_selection_left(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = prev_char_boundary(&self.input, self.cursor_pos);
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn extend_selection_right(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = next_char_boundary(&self.input, self.cursor_pos);
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn extend_selection_home(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = 0;
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn extend_selection_end(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = self.input.len();
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn extend_selection_word_left(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = prev_word_boundary(&self.input, self.cursor_pos);
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn extend_selection_word_right(&mut self) {
        self.ensure_selection_anchor();
        self.cursor_pos = next_word_boundary(&self.input, self.cursor_pos);
        self.normalize_selection_after_move();
        self.sync_editor();
    }

    pub fn clear_input(&mut self) {
        self.input.clear();
        self.cursor_pos = 0;
        self.input_selection_anchor = None;
        self.slash_selected = 0;
        self.slash_dismissed = false;
        self.history_idx = None;
        self.sync_editor();
    }

    pub fn set_input(&mut self, text: String) {
        self.cursor_pos = text.len();
        self.input = text;
        self.input_selection_anchor = None;
        self.slash_selected = 0;
        self.sync_editor();
    }

    pub fn delete_word_back(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        if pos == 0 {
            self.cursor_pos = 0;
            self.sync_editor();
            return;
        }
        let idx = prev_word_boundary(&self.input, pos);
        self.input.drain(idx..pos);
        self.cursor_pos = idx;
        self.slash_dismissed = false;
        self.slash_selected = 0;
        self.sync_editor();
    }

    pub fn delete_word_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        if pos >= self.input.len() {
            self.cursor_pos = self.input.len();
            self.sync_editor();
            return;
        }
        let end = next_word_boundary(&self.input, pos);
        self.input.drain(pos..end);
        self.cursor_pos = pos;
        self.slash_dismissed = false;
        self.slash_selected = 0;
        self.sync_editor();
    }

    pub fn kill_to_line_start(&mut self) {
        if self.delete_selection() {
            return;
        }
        let end = clamp_char_boundary(&self.input, self.cursor_pos);
        self.input.drain(..end);
        self.cursor_pos = 0;
        self.input_selection_anchor = None;
        self.sync_editor();
    }

    pub fn kill_to_line_end(&mut self) {
        if self.delete_selection() {
            return;
        }
        let pos = clamp_char_boundary(&self.input, self.cursor_pos);
        self.input.truncate(pos);
        self.input_selection_anchor = None;
        self.sync_editor();
    }

    /// Apply a `TuiEvent` coming from the host/agent runtime.
    pub fn apply_event(&mut self, ev: TuiEvent) {
        match ev {
            TuiEvent::AppendEntry(entry) => {
                self.entries.push(entry);
            }
            TuiEvent::StreamTextDelta(text) => {
                if let Some(TranscriptEntry::Assistant(last)) = self.entries.last_mut() {
                    last.push_str(&text);
                } else {
                    self.entries.push(TranscriptEntry::Assistant(text));
                }
            }
            TuiEvent::StreamThinkingDelta(text) => {
                if let Some(TranscriptEntry::Thinking { text: last, .. }) = self.entries.last_mut()
                {
                    last.push_str(&text);
                } else {
                    self.entries.push(TranscriptEntry::Thinking {
                        text,
                        collapsed: !self.config.show_thinking,
                    });
                }
            }
            TuiEvent::UpdateLastTool {
                output,
                status,
                diff,
            } => {
                if let Some(TranscriptEntry::Tool {
                    output: last_out,
                    status: last_status,
                    diff: last_diff,
                    ..
                }) = self
                    .entries
                    .iter_mut()
                    .rev()
                    .find(|e| matches!(e, TranscriptEntry::Tool { .. }))
                {
                    *last_out = output;
                    *last_status = status;
                    if !diff.is_empty() {
                        *last_diff = diff;
                    }
                }
            }
            TuiEvent::SetBusy(busy) => {
                if busy {
                    if self.turn_started_at.is_none() {
                        self.turn_started_at = Some(std::time::Instant::now());
                    }
                } else if let Some(started) = self.turn_started_at.take() {
                    let secs = started.elapsed().as_secs();
                    let should_emit = secs >= 1
                        || matches!(
                            self.entries.last(),
                            Some(TranscriptEntry::Assistant(_) | TranscriptEntry::Tool { .. })
                        );
                    if should_emit {
                        const VERBS: &[&str] =
                            &["Worked", "Baked", "Crunched", "Brewed", "Crafted"];
                        let verb = VERBS[self.timing_verb_idx % VERBS.len()];
                        self.timing_verb_idx = self.timing_verb_idx.wrapping_add(1);
                        let dur = format_duration_compact(secs.max(1));
                        let now = chrono::Local::now();
                        let h12 = match now.hour() % 12 {
                            0 => 12,
                            h => h,
                        };
                        let done = format!("{h12}:{:02}", now.minute());
                        self.entries.push(TranscriptEntry::System(format!(
                            "* {verb} for {dur} · done {done}"
                        )));
                    }
                }
                self.busy = busy;
            }
            TuiEvent::SetStatus(msg) => self.status_message = msg,
            TuiEvent::SetModel {
                display_name,
                provider,
            } => {
                self.model_name = display_name;
                self.provider_name = provider;
            }
            TuiEvent::SetEffort(effort) => self.effort = effort,
            TuiEvent::SetMode(mode) => self.mode = mode,
            TuiEvent::SetTheme(theme) => self.config.theme = theme,
            TuiEvent::SetFocusMode(enabled) => self.config.focus_mode = enabled,
            TuiEvent::SetShowMascot(enabled) => self.show_mascot = enabled,
            TuiEvent::SetFastMode(enabled) => self.config.fast_mode = enabled,
            TuiEvent::SetScrollSpeed(speed) => self.config.scroll_speed = speed.clamp(1, 10),
            TuiEvent::SetOutputStyle(style) => self.config.output_style = style,
            TuiEvent::SetUsage(usage) => self.usage = usage,
            TuiEvent::SetUsageSummary(summary) => self.usage_summary = summary,
            TuiEvent::SetContextStats(stats) => self.context_stats = stats,
            TuiEvent::SetDiff { title, lines } => {
                self.latest_diff_title = title;
                self.latest_diff = lines;
            }
            TuiEvent::SetSessions(sessions) => self.sessions = sessions,
            TuiEvent::SetCheckpoints(checkpoints) => self.checkpoints = checkpoints,
            TuiEvent::SetModels(models) => self.models = models,
            TuiEvent::SetSlashCommands(cmds) => self.slash_commands = cmds,
            TuiEvent::SetPermissionRules(rules) => self.permission_rules = rules,
            TuiEvent::OpenPermissionPrompt(prompt) => {
                self.active_modal = Some(ActiveModal::PermissionPromptModal(prompt));
            }
            TuiEvent::OpenInspector {
                title,
                subtitle,
                items,
            } => {
                self.active_modal = Some(ActiveModal::ListInspectorModal {
                    title,
                    subtitle,
                    items,
                    filter: String::new(),
                    selected: 0,
                    scroll: 0,
                });
            }
            TuiEvent::OpenModal(mut modal) => {
                if let ActiveModal::ApiErrorModal {
                    ref provider,
                    ref mut message,
                    ..
                } = modal
                {
                    let one_line = kraut_core::format_api_error_one_line(provider, message);
                    *message = one_line.clone();
                    if self.pending_error_for_dismiss.is_none() {
                        self.pending_error_for_dismiss = Some(one_line);
                    }
                }
                self.active_modal = Some(modal);
            }
            TuiEvent::SetBtwResponse { answer, streaming } => {
                if let Some(ActiveModal::BtwOverlay {
                    answer: cur,
                    streaming: st,
                    ..
                }) = &mut self.active_modal
                {
                    if let Some(next) = answer {
                        *cur = next;
                    }
                    *st = streaming;
                } else {
                    self.active_modal = Some(ActiveModal::BtwOverlay {
                        question: String::new(),
                        answer: answer.unwrap_or_default(),
                        streaming,
                        submitted: true,
                    });
                }
            }
            TuiEvent::AppendBtwDelta(delta) => {
                if let Some(ActiveModal::BtwOverlay { answer, .. }) = &mut self.active_modal {
                    answer.push_str(&delta);
                }
            }
            TuiEvent::SetArchiveStatus { message } => {
                if let Some(ActiveModal::ArchiveModal { status, .. }) = &mut self.active_modal {
                    *status = Some(message);
                }
            }
            TuiEvent::SetArchiveProgress {
                done,
                total,
                message,
            } => {
                if let Some(ActiveModal::ArchiveModal {
                    progress, status, ..
                }) = &mut self.active_modal
                {
                    *progress = Some((done, total, message.clone()));
                    *status = Some(message);
                }
            }
            TuiEvent::SetSessionId(id) => {
                self.session_id = id;
            }
            TuiEvent::OpenSandboxModal {
                policy,
                needs,
                overlay_files,
                tab,
                selected,
                secrets_stores,
            } => {
                self.pending_access_needs = needs.iter().filter(|n| n.allowed.is_none()).count();
                if tab == SandboxModalTab::Needs {
                    let max_pending_id = needs
                        .iter()
                        .filter(|n| n.allowed.is_none())
                        .map(|n| n.id)
                        .max()
                        .unwrap_or(0);
                    if max_pending_id > self.last_prompted_need_id {
                        self.last_prompted_need_id = max_pending_id;
                    }
                }
                self.sandbox_policy = policy.clone();
                self.detected_secrets_stores = secrets_stores;
                let clamped_sel = match tab {
                    SandboxModalTab::Policy => selected.min(SANDBOX_FIELD_COUNT.saturating_sub(1)),
                    SandboxModalTab::Needs => {
                        if needs.is_empty() {
                            0
                        } else {
                            selected.min(needs.len().saturating_sub(1))
                        }
                    }
                    SandboxModalTab::Overlay => {
                        if overlay_files.is_empty() {
                            0
                        } else {
                            selected.min(overlay_files.len().saturating_sub(1))
                        }
                    }
                };
                self.active_modal = Some(ActiveModal::SandboxModal {
                    tab,
                    selected: clamped_sel,
                    policy,
                    editing: None,
                    needs,
                    overlay_files,
                });
            }
            TuiEvent::SyncAccessNeeds {
                policy,
                needs,
                overlay_files,
                auto_prompt,
            } => {
                let pending_count = needs.iter().filter(|n| n.allowed.is_none()).count();
                let max_pending_id = needs
                    .iter()
                    .filter(|n| n.allowed.is_none())
                    .map(|n| n.id)
                    .max()
                    .unwrap_or(0);
                self.pending_access_needs = pending_count;
                self.sandbox_policy = policy.clone();
                if let Some(ActiveModal::SandboxModal {
                    needs: modal_needs,
                    overlay_files: modal_overlay,
                    ..
                }) = &mut self.active_modal
                {
                    *modal_needs = needs;
                    *modal_overlay = overlay_files;
                    if max_pending_id > self.last_prompted_need_id {
                        self.last_prompted_need_id = max_pending_id;
                    }
                } else if auto_prompt
                    && self.phase == ScreenPhase::Main
                    && self.active_modal.is_none()
                    && max_pending_id > self.last_prompted_need_id
                {
                    self.last_prompted_need_id = max_pending_id;
                    let first_pending = needs.iter().position(|n| n.allowed.is_none()).unwrap_or(0);
                    self.active_modal = Some(ActiveModal::SandboxModal {
                        tab: SandboxModalTab::Needs,
                        selected: first_pending,
                        policy,
                        editing: None,
                        needs,
                        overlay_files,
                    });
                }
            }
            TuiEvent::SetSandboxPolicy(policy) => {
                self.sandbox_policy = policy;
            }
            TuiEvent::SetDetectedSecretsStores(stores) => {
                self.detected_secrets_stores = stores;
            }
            TuiEvent::OpenRunNetworkModal { target, options } => {
                self.active_modal = Some(ActiveModal::RunNetworkModal {
                    target,
                    options,
                    selected: 0,
                });
            }
            TuiEvent::SetPendingAccessNeeds(count) => {
                self.pending_access_needs = count;
            }
            TuiEvent::SetBackgroundItems(items) => {
                self.background_items = items;
                let running: Vec<BackgroundItem> = self
                    .background_items
                    .iter()
                    .filter(|b| b.status == "running")
                    .cloned()
                    .collect();
                if let Some(ActiveModal::ExitConfirmModal {
                    items: cur,
                    selected,
                }) = &mut self.active_modal
                {
                    *cur = running;
                    if cur.is_empty() {
                        self.active_modal = None;
                    } else if *selected > 2 {
                        *selected = 0;
                    }
                }
            }
            TuiEvent::OpenBackgroundModal {
                items,
                max_concurrent,
            } => {
                let clamped = max_concurrent.clamp(1, 64);
                self.background_items = items.clone();
                self.max_concurrent_subagents = clamped;
                self.hovered_target = None;
                self.active_modal = Some(ActiveModal::BackgroundModal(Box::new(
                    BackgroundModalState {
                        items,
                        selected: 0,
                        scroll: 0,
                        max_concurrent: clamped,
                    },
                )));
            }
            TuiEvent::SetMaxConcurrentSubagents(n) => {
                let clamped = n.clamp(1, 64);
                self.max_concurrent_subagents = clamped;
                if let Some(ActiveModal::BackgroundModal(bg)) = &mut self.active_modal {
                    bg.max_concurrent = clamped;
                }
            }
            TuiEvent::SetPendingErrorForDismiss(opt) => {
                self.pending_error_for_dismiss = opt;
            }
            TuiEvent::InsertPromptText(text) => {
                if self.active_modal.is_none() && self.phase == ScreenPhase::Main {
                    self.replace_selection_or_insert_str(&text);
                }
            }
            TuiEvent::ClearTranscript => {
                self.entries.clear();
                self.scroll = 0;
                self.auto_scroll = true;
                self.expanded_tools.clear();
                self.tool_hitboxes.clear();
                self.click_regions.clear();
                self.modal_rect = None;
                self.pending_error_for_dismiss = None;
            }
            TuiEvent::Quit => {
                self.quit_exit = Some(TuiExit::Quit);
                self.should_quit = true;
            }
        }
    }
}

fn new_prompt_editor() -> ratatui_textarea::TextArea<'static> {
    let mut editor = ratatui_textarea::TextArea::default();
    editor.set_wrap_mode(ratatui_textarea::WrapMode::WordOrGlyph);
    editor.set_cursor_line_style(ratatui::style::Style::default());
    editor
}

fn byte_offset_to_row_col(text: &str, byte_idx: usize) -> (u16, u16) {
    let clamped = clamp_char_boundary(text, byte_idx);
    let mut row: usize = 0;
    let mut col: usize = 0;
    for ch in text[..clamped].chars() {
        if ch == '\n' {
            row = row.saturating_add(1);
            col = 0;
        } else {
            col = col.saturating_add(1);
        }
    }
    (
        u16::try_from(row).unwrap_or(u16::MAX),
        u16::try_from(col).unwrap_or(u16::MAX),
    )
}

pub fn char_count(s: &str) -> usize {
    s.chars().count()
}

pub fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn byte_idx_at_char(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

pub fn char_idx_at_byte(s: &str, byte_idx: usize) -> usize {
    let clamped = clamp_char_boundary(s, byte_idx);
    s[..clamped].chars().count()
}

pub fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub fn prev_word_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = clamp_char_boundary(s, byte_idx);
    while idx > 0 {
        let p = prev_char_boundary(s, idx);
        if !s[p..idx].chars().all(char::is_whitespace) {
            break;
        }
        idx = p;
    }
    while idx > 0 {
        let p = prev_char_boundary(s, idx);
        if s[p..idx].chars().all(char::is_whitespace) {
            break;
        }
        idx = p;
    }
    idx
}

pub fn next_word_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = clamp_char_boundary(s, byte_idx);
    while idx < s.len() {
        let n = next_char_boundary(s, idx);
        if s[idx..n].chars().all(char::is_whitespace) {
            break;
        }
        idx = n;
    }
    while idx < s.len() {
        let n = next_char_boundary(s, idx);
        if !s[idx..n].chars().all(char::is_whitespace) {
            break;
        }
        idx = n;
    }
    idx
}

/// Formats seconds compactly (`11s`, `2m 05s`, `1h 12m 16s`).
pub fn format_duration_compact(secs: u64) -> String {
    if secs >= 3600 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        format!("{h}h {m}m {s}s")
    } else if secs >= 60 {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}m {s:02}s")
    } else {
        format!("{secs}s")
    }
}

/// Formats a crisp 1-line paused status for a rate-limited turn or agent.
pub fn format_paused_rate_limit_line(label: &str, reset_hint: Option<&str>) -> String {
    let reason = match reset_hint {
        Some(r) if !r.trim().is_empty() => format!("rate limit · {}", r.trim()),
        _ => "rate limit".to_string(),
    };
    format!("Agent \"{label}\" paused ({reason})")
}

/// Default built-in slash commands matching Kraut Code & Claude Code ergonomics.
pub fn default_slash_commands() -> Vec<SlashItem> {
    vec![
        SlashItem::new(
            "/model",
            "[provider/model]",
            "Switch active model",
            "Session",
        ),
        SlashItem::new(
            "/effort",
            "[low|medium|high|xhigh|max]",
            "Set reasoning effort",
            "Session",
        ),
        SlashItem::new(
            "/permissions",
            "",
            "View mode & allow/deny/ask rules",
            "Safety",
        ),
        SlashItem::new(
            "/theme",
            "[name]",
            "Preview and select color theme",
            "Appearance",
        ),
        SlashItem::new(
            "/config",
            "",
            "Open interactive settings modal",
            "Appearance",
        ),
        SlashItem::new("/context", "", "Inspect token context breakdown", "Session"),
        SlashItem::new("/usage", "", "Show token usage and cost stats", "Session"),
        SlashItem::new("/diff", "", "View git diff and session edits", "Code"),
        SlashItem::new("/rewind", "", "Restore files to a checkpoint", "Code"),
        SlashItem::new("/resume", "", "Resume a previous session", "Session"),
        SlashItem::new("/clear", "", "Clear conversation transcript", "Session"),
        SlashItem::new(
            "/expand",
            "",
            "Expand or collapse tool outputs (ctrl+t)",
            "Session",
        ),
        SlashItem::new(
            "/compact",
            "[instructions]",
            "Compact conversation history",
            "Session",
        ),
        SlashItem::new("/btw", "<question>", "Ask a quick side question", "Session"),
        SlashItem::new("/mcp", "", "Inspect MCP servers and tools", "Extensions"),
        SlashItem::new("/hooks", "", "Inspect configured hooks", "Extensions"),
        SlashItem::new(
            "/memory",
            "",
            "Inspect project memory/context files",
            "Extensions",
        ),
        SlashItem::new("/skills", "", "List loaded skills", "Extensions"),
        SlashItem::new("/plugin", "", "Manage plugins", "Extensions"),
        SlashItem::new("/tasks", "", "View background tasks", "Runtime"),
        SlashItem::new(
            "/bg",
            "[prompt]",
            "Manage background shells & subagents",
            "Runtime",
        ),
        SlashItem::new("/agents", "", "Inspect subagents", "Runtime"),
        SlashItem::new("/workflows", "", "Inspect workflows", "Runtime"),
        SlashItem::new("/providers", "", "Show provider auth & models", "Runtime"),
        SlashItem::new("/status", "", "Show runtime & session status", "Runtime"),
        SlashItem::new("/doctor", "", "Run environment diagnostics", "Runtime"),
        SlashItem::new("/changelog", "", "View recent changes", "Help"),
        SlashItem::new(
            "/about",
            "",
            "Version, art, SHA-384 & PQC signing info",
            "Help",
        ),
        SlashItem::new(
            "/help",
            "",
            "Show commands, keys, flags & providers",
            "Help",
        ),
        SlashItem::new("/exit", "", "Exit Kraut Code", "Session"),
    ]
}

fn default_cli_flags_help() -> Vec<KeyValueItem> {
    vec![
        KeyValueItem::new("--model <model>", "Model alias or provider/model ID"),
        KeyValueItem::new("--effort <level>", "low | medium | high | xhigh | max"),
        KeyValueItem::new(
            "--permission-mode <mode>",
            "manual | acceptEdits | auto | plan | dontAsk | bypassPermissions",
        ),
        KeyValueItem::new(
            "--dangerously-skip-permissions",
            "Skip trust dialog & permission prompts",
        ),
        KeyValueItem::new("--continue / -c", "Continue most recent session in cwd"),
        KeyValueItem::new("--resume / -r [id]", "Resume a session by ID or latest"),
        KeyValueItem::new("--fork-session", "Fork resumed session into a new ID"),
        KeyValueItem::new(
            "--add-dir <path>",
            "Grant access to an additional directory",
        ),
        KeyValueItem::new(
            "--restricted",
            "Disable bypassPermissions and restrict tools",
        ),
        KeyValueItem::new("--safe-mode", "Load safe minimal configuration"),
        KeyValueItem::new("--debug [filter]", "Enable tracing logs to stderr"),
    ]
}

fn default_providers_help() -> Vec<KeyValueItem> {
    vec![
        KeyValueItem::new("Anthropic", "ANTHROPIC_API_KEY or ~/.config/kraut/key")
            .with_status(ItemStatus::Inactive),
        KeyValueItem::new("OpenAI", "OPENAI_API_KEY").with_status(ItemStatus::Inactive),
        KeyValueItem::new("Google Gemini", "GEMINI_API_KEY").with_status(ItemStatus::Inactive),
        KeyValueItem::new("OpenRouter", "OPENROUTER_API_KEY").with_status(ItemStatus::Inactive),
        KeyValueItem::new("Ollama / Local", "http://localhost:11434")
            .with_status(ItemStatus::Inactive),
    ]
}
