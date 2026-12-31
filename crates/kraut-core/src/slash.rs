use serde::{Deserialize, Serialize};
use std::fmt;

/// High-level grouping for slash commands, matching Claude Code's command palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlashCategory {
    Session,
    ConfigUi,
    AccountInfo,
    CloudIntegrations,
    Skills,
    Hidden,
}

impl SlashCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Session => "Session",
            Self::ConfigUi => "Config & UI",
            Self::AccountInfo => "Account & Info",
            Self::CloudIntegrations => "Cloud & Integrations",
            Self::Skills => "Skills",
            Self::Hidden => "Hidden",
        }
    }
}

impl fmt::Display for SlashCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Modal dialogs that the TUI can open directly in response to a slash command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModalKind {
    Help,
    Model,
    Effort,
    Providers,
    Config,
    Permissions,
    Resume,
    Rewind,
    Context,
    Tasks,
    Agents,
    Workflows,
    Mcp,
    Memory,
    Hooks,
    Skills,
    Plugins,
    Theme,
    OutputStyle,
    Keybindings,
    Status,
    Usage,
    Doctor,
    Changelog,
    Diff,
    Sandbox,
    Privacy,
    Statusline,
}

/// How the TUI or CLI dispatcher handles a resolved slash command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "modal", rename_all = "kebab-case")]
pub enum SlashAction {
    /// Opens a TUI modal/picker dialog.
    OpenModal(ModalKind),
    /// Cycles a mode/toggle or applies an inline argument value.
    CycleOrSet,
    /// Expands into a structured skill prompt sent to the agent.
    RunSkillPrompt,
    /// Executes an immediate local session or shell action.
    LocalAction,
    /// Cloud/desktop/account feature that shows an informational notice locally.
    CloudNotice,
    /// Registered for compatibility; currently a no-op stub.
    Stub,
}

/// Static definition of a slash command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashCommandDef {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub category: SlashCategory,
    pub description: &'static str,
    pub arg_hint: Option<&'static str>,
    pub hidden: bool,
    pub action: SlashAction,
}

impl SlashCommandDef {
    /// Returns true if `query` matches the canonical name or any alias (case-insensitive).
    pub fn matches_exact(&self, query: &str) -> bool {
        self.name.eq_ignore_ascii_case(query)
            || self.aliases.iter().any(|a| a.eq_ignore_ascii_case(query))
    }
}

const fn cmd(
    name: &'static str,
    aliases: &'static [&'static str],
    category: SlashCategory,
    description: &'static str,
    arg_hint: Option<&'static str>,
    hidden: bool,
    action: SlashAction,
) -> SlashCommandDef {
    SlashCommandDef {
        name,
        aliases,
        category,
        description,
        arg_hint,
        hidden,
        action,
    }
}

/// Complete registry of all 104 visible Claude Code 2.1.358 slash commands,
/// 8 hidden internal commands, and Kraut's `providers` command.
static SLASH_COMMANDS: &[SlashCommandDef] = &[
    // ── Session (25) ──────────────────────────────────────────────────────────
    cmd(
        "clear",
        &["reset", "new"],
        SlashCategory::Session,
        "Clear conversation history and start a fresh session",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "compact",
        &[],
        SlashCategory::Session,
        "Summarize older turns to free up context window space",
        Some("[instructions]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "context",
        &[],
        SlashCategory::Session,
        "Visualize token usage across the current context window",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Context),
    ),
    cmd(
        "autocompact",
        &[],
        SlashCategory::Session,
        "Toggle or configure automatic context compaction",
        Some("[on|off]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "resume",
        &["continue"],
        SlashCategory::Session,
        "Resume a previous conversation for this directory",
        Some("[session-id]"),
        false,
        SlashAction::OpenModal(ModalKind::Resume),
    ),
    cmd(
        "rewind",
        &["checkpoint", "undo"],
        SlashCategory::Session,
        "Rewind file edits and conversation to an earlier checkpoint",
        Some("[checkpoint-id]"),
        false,
        SlashAction::OpenModal(ModalKind::Rewind),
    ),
    cmd(
        "branch",
        &[],
        SlashCategory::Session,
        "Create a git or conversation branch from this point",
        Some("[name]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "fork",
        &[],
        SlashCategory::Session,
        "Fork the current session into a new independent session",
        Some("[name]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "subtask",
        &[],
        SlashCategory::Session,
        "Spawn a focused subagent task",
        Some("<prompt>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "btw",
        &[],
        SlashCategory::Session,
        "Ask a quick side question without polluting main context",
        Some("<question>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "background",
        &["bg"],
        SlashCategory::Session,
        "Run a prompt or task in the background",
        Some("<prompt>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "tasks",
        &["bashes"],
        SlashCategory::Session,
        "Inspect and manage background tasks and shell processes",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Tasks),
    ),
    cmd(
        "list-agents",
        &["peers"],
        SlashCategory::Session,
        "List running subagents and peer sessions",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Agents),
    ),
    cmd(
        "workflows",
        &[],
        SlashCategory::Session,
        "Browse and run configured workflows",
        Some("[name]"),
        false,
        SlashAction::OpenModal(ModalKind::Workflows),
    ),
    cmd(
        "goal",
        &[],
        SlashCategory::Session,
        "Set or inspect the active session goal",
        Some("[goal]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "loop",
        &["proactive"],
        SlashCategory::Session,
        "Toggle proactive loop mode or set proactivity level",
        Some("[ask|default|proactive]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "plan",
        &[],
        SlashCategory::Session,
        "Switch into read-only planning mode",
        Some("[prompt]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "recap",
        &[],
        SlashCategory::Session,
        "Print a concise summary of work completed so far",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "rename",
        &["name"],
        SlashCategory::Session,
        "Rename the current session",
        Some("<title>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "export",
        &[],
        SlashCategory::Session,
        "Export the current conversation (md/json) or copy files out of the active sandbox overlay",
        Some("[path] | <overlay-src> <host-dst>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "import",
        &[],
        SlashCategory::Session,
        "Import a host file or directory into the active sandbox overlay",
        Some("<host-path> [overlay-rel-dest]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "overview",
        &["dashboard"],
        SlashCategory::Session,
        "Show live overview of subagents, background tasks, frozen snapshots, and overlay edits",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "freeze",
        &["pause"],
        SlashCategory::Session,
        "Freeze and save the current session or subagent snapshot to resume later",
        Some("[label | list | resume <id> | rm <id>]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "copy",
        &[],
        SlashCategory::Session,
        "Copy the last assistant response to the clipboard",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "diff",
        &[],
        SlashCategory::Session,
        "View uncommitted git changes and session diffs",
        Some("[path]"),
        false,
        SlashAction::OpenModal(ModalKind::Diff),
    ),
    cmd(
        "cd",
        &[],
        SlashCategory::Session,
        "Change the active working directory",
        Some("<dir>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "add-dir",
        &[],
        SlashCategory::Session,
        "Grant access to an additional workspace directory",
        Some("<dir>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "archive",
        &["backup"],
        SlashCategory::Session,
        "Inspect session disk sizes and archive selected chats to .zip",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "exit",
        &["quit"],
        SlashCategory::Session,
        "Exit Kraut Code",
        None,
        false,
        SlashAction::LocalAction,
    ),
    // ── ConfigUi (29 + 1 providers = 30) ──────────────────────────────────────
    cmd(
        "config",
        &["settings"],
        SlashCategory::ConfigUi,
        "Open interactive settings editor",
        Some("[key] [value]"),
        false,
        SlashAction::OpenModal(ModalKind::Config),
    ),
    cmd(
        "model",
        &[],
        SlashCategory::ConfigUi,
        "Switch the active model or open the model picker",
        Some("[model]"),
        false,
        SlashAction::OpenModal(ModalKind::Model),
    ),
    cmd(
        "effort",
        &[],
        SlashCategory::ConfigUi,
        "Set or cycle reasoning effort level",
        Some("[low|medium|high|xhigh|max]"),
        false,
        SlashAction::OpenModal(ModalKind::Effort),
    ),
    cmd(
        "fast",
        &[],
        SlashCategory::ConfigUi,
        "Toggle fast output mode",
        Some("[on|off]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "permissions",
        &["allowed-tools"],
        SlashCategory::ConfigUi,
        "View and manage tool permission allow/deny rules",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Permissions),
    ),
    cmd(
        "auto-mode-setup",
        &[],
        SlashCategory::ConfigUi,
        "Configure safety guardrails for auto permission mode",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Permissions),
    ),
    cmd(
        "sandbox",
        &[],
        SlashCategory::ConfigUi,
        "Live sandbox policy editor (paths, env, net read/write, ports, limits, overlay, detected needs)",
        Some("[off|auto|strict|needs]"),
        false,
        SlashAction::OpenModal(ModalKind::Sandbox),
    ),
    cmd(
        "hooks",
        &[],
        SlashCategory::ConfigUi,
        "Inspect and manage lifecycle hook commands",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Hooks),
    ),
    cmd(
        "memory",
        &[],
        SlashCategory::ConfigUi,
        "Inspect and edit loaded CLAUDE.md / KRAUT.md memory files",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Memory),
    ),
    cmd(
        "mcp",
        &[],
        SlashCategory::ConfigUi,
        "Inspect MCP servers, status, and exposed tools",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Mcp),
    ),
    cmd(
        "skills",
        &[],
        SlashCategory::ConfigUi,
        "List and manage installed skills",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Skills),
    ),
    cmd(
        "plugin",
        &["plugins", "marketplace"],
        SlashCategory::ConfigUi,
        "Manage plugins and browse marketplaces",
        Some("[install|remove|list]"),
        false,
        SlashAction::OpenModal(ModalKind::Plugins),
    ),
    cmd(
        "reload-plugins",
        &[],
        SlashCategory::ConfigUi,
        "Reload plugins from disk without restarting",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "reload-skills",
        &[],
        SlashCategory::ConfigUi,
        "Reload skill definitions from disk",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "output-style",
        &[],
        SlashCategory::ConfigUi,
        "Set response style (default, concise, explanatory, learning)",
        Some("[style]"),
        false,
        SlashAction::OpenModal(ModalKind::OutputStyle),
    ),
    cmd(
        "statusline",
        &[],
        SlashCategory::ConfigUi,
        "Configure the TUI status line items",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Statusline),
    ),
    cmd(
        "theme",
        &[],
        SlashCategory::ConfigUi,
        "Switch the UI color theme",
        Some("[theme]"),
        false,
        SlashAction::OpenModal(ModalKind::Theme),
    ),
    cmd(
        "color",
        &[],
        SlashCategory::ConfigUi,
        "Set terminal color mode or accent color",
        Some("[color]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "tui",
        &[],
        SlashCategory::ConfigUi,
        "Switch terminal UI layout mode",
        Some("[default|compact|fullscreen]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "focus",
        &[],
        SlashCategory::ConfigUi,
        "Toggle distraction-free focus mode",
        Some("[on|off]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "scroll-speed",
        &[],
        SlashCategory::ConfigUi,
        "Adjust viewport scroll speed",
        Some("[lines]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "keybindings",
        &[],
        SlashCategory::ConfigUi,
        "View and customize keyboard shortcuts",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Keybindings),
    ),
    cmd(
        "terminal-setup",
        &[],
        SlashCategory::ConfigUi,
        "Configure terminal keybindings (e.g. Shift+Enter newline)",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "ide",
        &[],
        SlashCategory::ConfigUi,
        "Connect or inspect IDE integration",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "voice",
        &[],
        SlashCategory::ConfigUi,
        "Show live voice dictation launcher guidance (kraut gui or terminal note)",
        Some("[on|off]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "chrome",
        &[],
        SlashCategory::ConfigUi,
        "Connect Chrome browser automation extension",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "privacy-settings",
        &[],
        SlashCategory::ConfigUi,
        "Review telemetry and data privacy preferences",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Privacy),
    ),
    cmd(
        "update-config",
        &[],
        SlashCategory::ConfigUi,
        "Ask the agent to update Kraut/Claude settings",
        Some("<change>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "fewer-permission-prompts",
        &[],
        SlashCategory::ConfigUi,
        "Review recent approvals to suggest allowlist rules",
        None,
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "providers",
        &["provider"],
        SlashCategory::ConfigUi,
        "Manage API providers, endpoints, and credentials",
        Some("[name]"),
        false,
        SlashAction::OpenModal(ModalKind::Providers),
    ),
    cmd(
        "search",
        &["payments", "web-search"],
        SlashCategory::ConfigUi,
        "Configure web search provider (default: Brave) and x402 agentic payments",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Providers),
    ),
    cmd(
        "kev",
        &["auto-router"],
        SlashCategory::ConfigUi,
        "Opt in or manage the optional local Kev-0.6B decision model for --model auto",
        None,
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "mascot",
        &[],
        SlashCategory::ConfigUi,
        "Toggle the Our Lady pixel-art mascot next to the header (off by default)",
        Some("[on|off]"),
        false,
        SlashAction::LocalAction,
    ),
    // ── AccountInfo (19) ──────────────────────────────────────────────────────
    cmd(
        "login",
        &[],
        SlashCategory::AccountInfo,
        "Authenticate with an API provider or account",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "keys",
        &["key-vault", "api-keys"],
        SlashCategory::AccountInfo,
        "Inspect OS keyring keys, stale flags, and loose plaintext keys",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Providers),
    ),
    cmd(
        "logout",
        &[],
        SlashCategory::AccountInfo,
        "Clear saved session credentials",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "status",
        &[],
        SlashCategory::AccountInfo,
        "Show session, model, provider, and config status",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Status),
    ),
    cmd(
        "about",
        &["ver", "version"],
        SlashCategory::AccountInfo,
        "Show Kraut Code version, Our Lady art, binary SHA-384, and PQC signing info",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Status),
    ),
    cmd(
        "help",
        &[],
        SlashCategory::AccountInfo,
        "Show available commands and keyboard shortcuts",
        Some("[command]"),
        false,
        SlashAction::OpenModal(ModalKind::Help),
    ),
    cmd(
        "usage",
        &["cost", "stats"],
        SlashCategory::AccountInfo,
        "Show token usage and estimated session cost",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Usage),
    ),
    cmd(
        "usage-credits",
        &[],
        SlashCategory::AccountInfo,
        "View remaining usage credits and billing status",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "rate-limit-options",
        &[],
        SlashCategory::AccountInfo,
        "Configure behavior when hitting API rate limits",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "upgrade",
        &[],
        SlashCategory::AccountInfo,
        "View plan upgrade options",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "doctor",
        &["checkup"],
        SlashCategory::AccountInfo,
        "Run environment, config, and connectivity diagnostics",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Doctor),
    ),
    cmd(
        "debug",
        &[],
        SlashCategory::AccountInfo,
        "Toggle verbose debug diagnostics",
        Some("[on|off]"),
        false,
        SlashAction::CycleOrSet,
    ),
    cmd(
        "bug",
        &["share"],
        SlashCategory::AccountInfo,
        "Report a bug or export a sanitized debug bundle",
        Some("[description]"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "feedback",
        &[],
        SlashCategory::AccountInfo,
        "Send feedback about Kraut Code",
        Some("[message]"),
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "changelog",
        &["release-notes"],
        SlashCategory::AccountInfo,
        "View recent release notes and changes",
        None,
        false,
        SlashAction::OpenModal(ModalKind::Changelog),
    ),
    cmd(
        "insights",
        &[],
        SlashCategory::AccountInfo,
        "Analyze session activity and coding patterns",
        None,
        false,
        SlashAction::LocalAction,
    ),
    // Unreleased / cloud-only upstream command kept as stub for compatibility.
    cmd(
        "powerup",
        &[],
        SlashCategory::AccountInfo,
        "Interactive walkthrough of tips and power features (planned / unreleased)",
        None,
        false,
        SlashAction::Stub,
    ),
    cmd(
        "team-onboarding",
        &[],
        SlashCategory::AccountInfo,
        "Generate onboarding guidance for a repository",
        None,
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "mobile",
        &["ios", "android"],
        SlashCategory::AccountInfo,
        "Show mobile companion pairing information",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "stickers",
        &[],
        SlashCategory::AccountInfo,
        "Order stickers",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    // Unreleased upstream command kept as stub for compatibility.
    cmd(
        "radio",
        &[],
        SlashCategory::AccountInfo,
        "Toggle ambient coding radio (planned / unreleased)",
        None,
        false,
        SlashAction::Stub,
    ),
    // ── CloudIntegrations (9) ─────────────────────────────────────────────────
    cmd(
        "remote-control",
        &["rc"],
        SlashCategory::CloudIntegrations,
        "Control this local session from another device",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "remote-env",
        &[],
        SlashCategory::CloudIntegrations,
        "Configure remote cloud execution environments",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "teleport",
        &["tp"],
        SlashCategory::CloudIntegrations,
        "Hand off the session between local and cloud environments",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "web-setup",
        &[],
        SlashCategory::CloudIntegrations,
        "Configure web companion access",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "desktop",
        &["app"],
        SlashCategory::CloudIntegrations,
        "Open or link the desktop app",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "schedule",
        &["routines"],
        SlashCategory::CloudIntegrations,
        "Schedule recurring remote routines",
        Some("[cron|list]"),
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "autofix-pr",
        &[],
        SlashCategory::CloudIntegrations,
        "Automatically monitor and fix failing CI checks on a PR",
        Some("[pr-number]"),
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "install-github-app",
        &[],
        SlashCategory::CloudIntegrations,
        "Set up GitHub App integration for this repository",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    cmd(
        "install-slack-app",
        &[],
        SlashCategory::CloudIntegrations,
        "Set up Slack App integration",
        None,
        false,
        SlashAction::CloudNotice,
    ),
    // ── Skills (22) ───────────────────────────────────────────────────────────
    cmd(
        "init",
        &[],
        SlashCategory::Skills,
        "Initialize a CLAUDE.md / KRAUT.md guide for this repository",
        None,
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "code-review",
        &["review"],
        SlashCategory::Skills,
        "Review current changes or a pull request for bugs and style",
        Some("[pr-or-path]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "security-review",
        &[],
        SlashCategory::Skills,
        "Audit pending changes for security vulnerabilities",
        Some("[path]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "simplify",
        &[],
        SlashCategory::Skills,
        "Review modified code for simplification and cleanup opportunities",
        Some("[path]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "verify",
        &[],
        SlashCategory::Skills,
        "Verify recent changes by running relevant checks and tests",
        Some("[target]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "run",
        &[],
        SlashCategory::Skills,
        "Run a command in WASIX/OS sandbox overlay or dispatch an azci workflow",
        Some("<cmd> | ci | ci:push | <workflow.yml>"),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "ci",
        &[],
        SlashCategory::Skills,
        "Run any azci CI/mesh command via the built-in azci library (add nodes, install azci, manage networks/secrets/caches, run jobs)",
        Some(
            "<subcommand> [args...] (run, status, check, node, network, install, stats, secret, cache, list, remove)",
        ),
        false,
        SlashAction::LocalAction,
    ),
    cmd(
        "run-skill-generator",
        &[],
        SlashCategory::Skills,
        "Generate a reusable skill definition from this workspace",
        Some("[name]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "batch",
        &[],
        SlashCategory::Skills,
        "Decompose and execute a large change in parallel batches",
        Some("<instruction>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "deep-research",
        &[],
        SlashCategory::Skills,
        "Conduct thorough multi-step codebase or topic research",
        Some("<question>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "claude-api",
        &[],
        SlashCategory::Skills,
        "Help build applications using the Anthropic / Claude API",
        Some("[task]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "plugin-authoring",
        &[],
        SlashCategory::Skills,
        "Scaffold and author a new plugin",
        Some("[name]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "workflow-authoring",
        &[],
        SlashCategory::Skills,
        "Design and author a multi-step workflow",
        Some("[name]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "dataviz",
        &[],
        SlashCategory::Skills,
        "Create data visualizations and charts",
        Some("<prompt>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "design",
        &[],
        SlashCategory::Skills,
        "Draft UI/UX or system design artifacts",
        Some("<prompt>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "design-sync",
        &[],
        SlashCategory::Skills,
        "Synchronize implementation with design specs or tokens",
        Some("[target]"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "slides",
        &[],
        SlashCategory::Skills,
        "Create a presentation slide deck",
        Some("<topic>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "whiteboard",
        &[],
        SlashCategory::Skills,
        "Sketch architecture diagrams on a collaborative whiteboard",
        Some("<topic>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "artifacts",
        &[],
        SlashCategory::Skills,
        "Browse and manage generated artifacts",
        None,
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "artifact-capabilities",
        &[],
        SlashCategory::Skills,
        "Inspect capabilities supported by artifact renderers",
        None,
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "artifact-diagramming",
        &[],
        SlashCategory::Skills,
        "Generate structured diagrams as artifacts",
        Some("<topic>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "android-widget-builder",
        &[],
        SlashCategory::Skills,
        "Scaffold and build an Android home screen widget",
        Some("<spec>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    cmd(
        "iphone-widget-builder",
        &[],
        SlashCategory::Skills,
        "Scaffold and build an iOS WidgetKit widget",
        Some("<spec>"),
        false,
        SlashAction::RunSkillPrompt,
    ),
    // ── Hidden (8) ────────────────────────────────────────────────────────────
    cmd(
        "heapdump",
        &[],
        SlashCategory::Hidden,
        "Write a diagnostic memory snapshot",
        None,
        true,
        SlashAction::LocalAction,
    ),
    cmd(
        "passes",
        &[],
        SlashCategory::Hidden,
        "Share or manage guest passes",
        None,
        true,
        SlashAction::CloudNotice,
    ),
    cmd(
        "setup-bedrock",
        &[],
        SlashCategory::Hidden,
        "Configure AWS Bedrock provider integration",
        None,
        true,
        SlashAction::OpenModal(ModalKind::Providers),
    ),
    cmd(
        "setup-vertex",
        &[],
        SlashCategory::Hidden,
        "Configure Google Cloud Vertex AI provider integration",
        None,
        true,
        SlashAction::OpenModal(ModalKind::Providers),
    ),
    cmd(
        "extra-usage",
        &[],
        SlashCategory::Hidden,
        "Configure extra usage billing limits",
        None,
        true,
        SlashAction::CloudNotice,
    ),
    cmd(
        "agents",
        &[],
        SlashCategory::Hidden,
        "Open agent definitions manager",
        None,
        true,
        SlashAction::OpenModal(ModalKind::Agents),
    ),
    // Internal cloud/remote workflow trampolines kept as stubs for compatibility.
    cmd(
        "workflow-launch-exec",
        &[],
        SlashCategory::Hidden,
        "Internal command to launch a workflow execution (cloud / unreleased)",
        Some("<workflow-id>"),
        true,
        SlashAction::Stub,
    ),
    cmd(
        "__remote-workflow",
        &[],
        SlashCategory::Hidden,
        "Internal remote workflow trampoline (cloud / unreleased)",
        Some("<payload>"),
        true,
        SlashAction::Stub,
    ),
];

/// Returns all registered slash commands (including hidden and Kraut extensions).
pub fn all_commands() -> &'static [SlashCommandDef] {
    SLASH_COMMANDS
}

/// Looks up a command by canonical name or any alias (case-insensitive).
/// Strips a leading `/` and surrounding whitespace if present.
pub fn find_command(name: &str) -> Option<&'static SlashCommandDef> {
    let trimmed = name.trim();
    let needle = trimmed.strip_prefix('/').unwrap_or(trimmed);
    if needle.is_empty() {
        return None;
    }
    SLASH_COMMANDS.iter().find(|c| c.matches_exact(needle))
}

/// Parses a slash command input line into `(command_name, trimmed_args)`.
///
/// Returns `None` if the line doesn't start with `/`, has no command name,
/// or looks like a filesystem path containing another `/`.
pub fn parse_slash_input(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('/')?;
    if rest.is_empty() {
        return None;
    }
    let (cmd_name, args) = match rest.find(char::is_whitespace) {
        Some(idx) => (&rest[..idx], rest[idx..].trim()),
        None => (rest, ""),
    };
    if cmd_name.is_empty() || cmd_name.contains('/') {
        return None;
    }
    Some((cmd_name, args))
}

/// Returns commands matching `prefix` across canonical names and aliases.
///
/// Hidden commands are omitted unless `include_hidden` is true or `prefix`
/// matches their name or alias exactly. Results are sorted by match quality
/// (exact > prefix > substring > fuzzy subsequence) and then canonical name.
pub fn complete_commands(prefix: &str, include_hidden: bool) -> Vec<&'static SlashCommandDef> {
    let trimmed = prefix.trim();
    let query = trimmed
        .strip_prefix('/')
        .unwrap_or(trimmed)
        .to_ascii_lowercase();

    if query.is_empty() {
        let mut list: Vec<&'static SlashCommandDef> = SLASH_COMMANDS
            .iter()
            .filter(|c| include_hidden || !c.hidden)
            .collect();
        list.sort_by_key(|c| (c.category, c.name));
        return list;
    }

    let mut ranked: Vec<(u8, &'static SlashCommandDef)> = SLASH_COMMANDS
        .iter()
        .filter_map(|def| {
            let exact = def.matches_exact(&query);
            if def.hidden && !include_hidden && !exact {
                return None;
            }
            let score = match_score(def, &query)?;
            Some((score, def))
        })
        .collect();

    ranked.sort_by(|(sa, a), (sb, b)| sa.cmp(sb).then_with(|| a.name.cmp(b.name)));
    ranked.into_iter().map(|(_, def)| def).collect()
}

fn match_score(def: &SlashCommandDef, query_lower: &str) -> Option<u8> {
    let name_lower = def.name.to_ascii_lowercase();
    if name_lower == query_lower {
        return Some(0);
    }
    if def
        .aliases
        .iter()
        .any(|a| a.eq_ignore_ascii_case(query_lower))
    {
        return Some(1);
    }
    if name_lower.starts_with(query_lower) {
        return Some(2);
    }
    if def
        .aliases
        .iter()
        .any(|a| a.to_ascii_lowercase().starts_with(query_lower))
    {
        return Some(3);
    }
    if name_lower.contains(query_lower) {
        return Some(4);
    }
    if def
        .aliases
        .iter()
        .any(|a| a.to_ascii_lowercase().contains(query_lower))
    {
        return Some(5);
    }
    if is_subsequence(query_lower, &name_lower) {
        return Some(6);
    }
    if def
        .aliases
        .iter()
        .any(|a| is_subsequence(query_lower, &a.to_ascii_lowercase()))
    {
        return Some(7);
    }
    None
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut hay = haystack.chars();
    for ch in needle.chars() {
        if !hay.any(|h| h == ch) {
            return false;
        }
    }
    true
}

/// Returns the expanded prompt for built-in skill slash commands (matching Claude Code's
/// skill-backed `/` commands such as `/code-review`, `/init`, `/security-review`, etc.).
pub fn skill_prompt_for(command: &str, args: &str) -> Option<String> {
    let name = command.trim_start_matches('/').to_ascii_lowercase();
    let canonical = find_command(&name).map_or(name.as_str(), |d| d.name);
    let base = match canonical {
        "init" => {
            "Inspect this repository and create or update CLAUDE.md (or AGENTS.md if already used) with concise build, test, lint, architecture, and convention instructions."
        }
        "code-review" => {
            "Perform a thorough code review of the current git diff (or requested target). Focus on correctness bugs, edge cases, regressions, security issues, panics/unwraps, and unnecessary complexity. Cite exact files and line numbers."
        }
        "security-review" => {
            "Perform a security review of the current changes or repository. Check auth/authorization, input validation, injection, secret exposure, unsafe code, supply-chain dependencies, and sandbox boundaries. Report concrete findings ranked by severity."
        }
        "simplify" => {
            "Review the recently changed code for opportunities to simplify, remove duplication, tighten error handling, and improve clarity without changing behavior or scope."
        }
        "verify" => {
            "Run the repository's formatting, lint, and test checks (or inspect CI status if local build is constrained), diagnose any failures, and report verified pass/fail results."
        }
        "run-skill-generator" => {
            "Design and scaffold a reusable SKILL.md skill file for the requested workflow under .kraut/skills/ (or .claude/skills/), following Claude Code / Kraut Code conventions."
        }
        "batch" => {
            "Plan and execute the requested batch change across matching files in parallel where safe, verifying consistency and summarizing every changed file."
        }
        "deep-research" => {
            "Conduct thorough multi-source research on the topic using repository files and web tools, cross-check key claims, and write a concise structured report with citations."
        }
        "claude-api" => {
            "Help implement, debug, or review code using the Anthropic Claude API / Messages API (models, prompt caching, tool use, structured outputs, streaming, and error handling)."
        }
        "plugin-authoring" => {
            "Scaffold or review a Kraut Code / Claude Code plugin (manifest, slash commands, SKILL.md skills, hooks, and MCP server configuration)."
        }
        "workflow-authoring" => {
            "Author or review a multi-step workflow (GitHub Actions CI/release YAML or agent workflow definition), checking permissions, caching, secrets handling, and failure paths."
        }
        "dataviz" => {
            "Analyze the provided data and produce a clear, accurate visualization (SVG/HTML chart, Mermaid diagram, or terminal-friendly summary) with labeled axes and key takeaways."
        }
        "design" => {
            "Design a clean, cohesive UI/UX layout or visual specification for the requested feature, considering typography, hierarchy, contrast, keyboard navigation, and responsive sizes."
        }
        "design-sync" => {
            "Audit UI implementation against the design spec/tokens (colors, spacing, typography, states) and propose or apply minimal fixes to eliminate drift."
        }
        "slides" => {
            "Create a concise, well-structured slide deck outline (or HTML/Markdown presentation) tailored to the audience with clear narrative flow and speaker notes."
        }
        "whiteboard" => {
            "Create a clear architectural diagram or whiteboard sketch using Mermaid or ASCII art showing components, data flow, boundaries, and open questions."
        }
        "artifacts" => {
            "Create or update a clean standalone Markdown/HTML artifact summarizing the requested output with diagrams, tables, and actionable details."
        }
        "artifact-capabilities" => {
            "Explain supported artifact formats (Markdown, Mermaid, HTML/SVG, interactive widgets) and recommend the best format for the user's goal."
        }
        "artifact-diagramming" => {
            "Produce accurate, syntax-checked Mermaid diagrams (flowchart, sequence, state, class, ER, or XY chart) illustrating the requested system or flow."
        }
        "android-widget-builder" => {
            "Design and implement an Android home-screen widget (Kotlin/AppWidgetProvider or Jetpack Glance) with responsive layout, states, and update scheduling."
        }
        "iphone-widget-builder" => {
            "Design and implement an iOS home-screen widget (SwiftUI WidgetKit) with TimelineProvider, supported families, deep links, and placeholder states."
        }
        "team-onboarding" => {
            "Generate a concise team onboarding guide for this repository covering setup, key directories, run/test commands, deployment workflow, and common gotchas."
        }
        "update-config" => {
            "Inspect the current Kraut Code / Claude Code settings and propose or apply the requested configuration update cleanly without overwriting unrelated fields."
        }
        "fewer-permission-prompts" => {
            "Analyze recent tool approvals/denials and suggest safe, tightly scoped allow-list permission rules for .claude/settings.local.json (avoiding overly broad wildcards)."
        }
        _ => return None,
    };
    let trimmed = args.trim();
    if trimmed.is_empty() {
        Some(base.to_string())
    } else {
        Some(format!("{base}\n\nTarget / instructions: {trimmed}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn registry_counts_match_spec() {
        let all = all_commands();
        let visible = all.iter().filter(|c| !c.hidden).count();
        let hidden = all.iter().filter(|c| c.hidden).count();
        // 104 Claude Code visible + 11 Kraut (`providers`, `search`, `kev`, `keys`, `archive`, `about`, `mascot`, `ci`, `import`, `overview`, `freeze`) = 115 visible; 8 hidden; 123 total.
        assert_eq!(visible, 115);
        assert_eq!(hidden, 8);
        assert_eq!(all.len(), 123);

        let count_cat = |cat| all.iter().filter(|c| c.category == cat).count();
        assert_eq!(count_cat(SlashCategory::Session), 29);
        assert_eq!(count_cat(SlashCategory::ConfigUi), 33);
        assert_eq!(count_cat(SlashCategory::AccountInfo), 21);
        assert_eq!(count_cat(SlashCategory::CloudIntegrations), 9);
        assert_eq!(count_cat(SlashCategory::Skills), 23);
        assert_eq!(count_cat(SlashCategory::Hidden), 8);
    }

    #[test]
    fn names_and_aliases_are_globally_unique() {
        let mut seen = HashSet::new();
        for def in all_commands() {
            let name = def.name.to_ascii_lowercase();
            assert!(seen.insert(name.clone()), "duplicate command name: {name}");
            for alias in def.aliases {
                let a = alias.to_ascii_lowercase();
                assert!(
                    seen.insert(a.clone()),
                    "duplicate alias '{a}' on command '{}'",
                    def.name
                );
            }
        }
    }

    #[test]
    fn find_command_matches_names_aliases_and_leading_slash() {
        assert_eq!(find_command("clear").unwrap().name, "clear");
        assert_eq!(find_command("/reset").unwrap().name, "clear");
        assert_eq!(find_command("/NEW").unwrap().name, "clear");
        assert_eq!(find_command("rc").unwrap().name, "remote-control");
        assert_eq!(find_command("tp").unwrap().name, "teleport");
        assert_eq!(find_command("marketplace").unwrap().name, "plugin");
        assert_eq!(find_command("bashes").unwrap().name, "tasks");
        assert_eq!(find_command("provider").unwrap().name, "providers");
        assert_eq!(
            find_command("/__remote-workflow").unwrap().name,
            "__remote-workflow"
        );
        assert!(find_command("nonexistent-cmd").is_none());
        assert!(find_command("/").is_none());
    }

    #[test]
    fn parse_slash_input_extracts_command_and_args() {
        assert_eq!(parse_slash_input("/clear"), Some(("clear", "")));
        assert_eq!(
            parse_slash_input("  /model  claude-opus-4-6  "),
            Some(("model", "claude-opus-4-6"))
        );
        assert_eq!(
            parse_slash_input("/compact focus on auth"),
            Some(("compact", "focus on auth"))
        );
        assert_eq!(parse_slash_input("hello world"), None);
        assert_eq!(parse_slash_input("/"), None);
        assert_eq!(parse_slash_input("/   "), None);
        assert_eq!(parse_slash_input("/usr/local/bin/cargo"), None);
    }

    #[test]
    fn complete_commands_filters_hidden_and_ranks_matches() {
        let default_list = complete_commands("", false);
        assert_eq!(default_list.len(), 115);
        assert!(default_list.iter().all(|c| !c.hidden));

        let with_hidden = complete_commands("", true);
        assert_eq!(with_hidden.len(), 123);

        // Hidden excluded on prefix match
        let hidden_prefix = complete_commands("heap", false);
        assert!(hidden_prefix.is_empty());

        // Hidden included on exact match even when include_hidden is false
        let hidden_exact = complete_commands("/heapdump", false);
        assert_eq!(hidden_exact.len(), 1);
        assert_eq!(hidden_exact[0].name, "heapdump");

        // Exact match ranks first
        let plan = complete_commands("plan", false);
        assert_eq!(plan[0].name, "plan");

        // Alias match finds canonical command
        let stats = complete_commands("stats", false);
        assert_eq!(stats[0].name, "usage");

        // Fuzzy subsequence match works
        let fuzzy = complete_commands("crv", false);
        assert!(fuzzy.iter().any(|c| c.name == "code-review"));
    }

    #[test]
    fn every_skill_prompt_command_has_expanded_prompt() {
        for def in all_commands() {
            if def.action == SlashAction::RunSkillPrompt {
                let prompt = skill_prompt_for(def.name, "src/main.rs");
                assert!(
                    prompt
                        .as_deref()
                        .is_some_and(|p| p.contains("src/main.rs") && p.len() > 20),
                    "missing skill prompt for /{}",
                    def.name
                );
            }
        }
        assert!(skill_prompt_for("review", "HEAD~1").is_some());
        assert!(skill_prompt_for("help", "").is_none());
    }
}
