use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    StreamJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InputFormat {
    Text,
    StreamJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PermissionPromptTarget {
    Host,
    None,
}

#[derive(Debug, Parser)]
#[command(
    name = "kraut",
    about = "Kraut Code — Claude Code CLI clone in Rust with ratatui",
    long_about = "Fast, single-binary Rust coding agent compatible with Claude Code settings, flags, sessions, hooks, and MCP configs.\nSupports Claude aliases and OpenCode-style provider:model / provider/model selection.\nWebsite: https://krautcode.app",
    after_help = "\
Examples:
  kraut                                                       Start interactive TUI
  kraut --model ant:opus                                      Anthropic Opus (or sonnet, haiku, fable)
  kraut --model venice:abliteration-abliterated-model-large-v2
                                                              Venice.ai abliterated GLM 5.3 (ZDR)
  kraut --model hetzner:glm-5.3                               Hetzner AI Inference (EU / GDPR)
  kraut --model tinfoil:llama3-3-70b                          Tinfoil TEE confidential compute
  kraut --model scaleway:qwen3-coder-30b-a3b-instruct         Scaleway EU (ZDR by default)
  kraut --model ollama:qwen3-coder                            Local Ollama (auto tag parser)
  kraut --model hf:gemma --auto-install                       Built-in local engine (MLX / PyTorch)
  kraut -p \"explain this repo\" --output-format stream-json    Headless streaming JSON mode

Provider setup & docs:
  kraut providers                                             List all 27 providers grouped by type
  kraut providers --category private                          Show ZDR / EU / TEE / abliterated hosts
  kraut providers info venice                                 Setup card, keyring cmd, docs & examples
  kraut auth login --provider venice --key \"$VENICE_API_KEY\"
  kraut engine diag                                           Check Apple Silicon / CUDA / local runtimes",
    version,
    disable_version_flag = true
)]
pub struct Cli {
    /// Your initial prompt
    pub prompt: Option<String>,

    // -------------------------------------------------------------------------
    // Documented flags — Session
    // -------------------------------------------------------------------------
    /// Continue the most recent conversation in the current directory
    #[arg(short = 'c', long = "continue")]
    pub continue_session: bool,

    /// Resume a conversation by session ID or name, or pick from a list (optionally with a search term)
    #[arg(
        short = 'r',
        long = "resume",
        value_name = "value",
        num_args = 0..=1,
        require_equals = true
    )]
    pub resume: Option<Option<String>>,

    /// When resuming, create a new session ID instead of reusing the original
    #[arg(long = "fork-session")]
    pub fork_session: bool,

    /// Resume a session linked to a PR by number or URL, or pick from a list
    #[arg(
        long = "from-pr",
        value_name = "value",
        num_args = 0..=1,
        require_equals = true
    )]
    pub from_pr: Option<Option<String>>,

    /// Use a specific session ID for the conversation (must be a valid UUID)
    #[arg(long = "session-id", value_name = "uuid")]
    pub session_id: Option<String>,

    /// Set a display name for this session
    #[arg(short = 'n', long = "name", value_name = "name")]
    pub name: Option<String>,

    /// Start the session in the background and return immediately
    #[arg(long = "bg", visible_alias = "background")]
    pub background: bool,

    /// Create a git worktree for this session (optionally named)
    #[arg(
        short = 'w',
        long = "worktree",
        value_name = "name",
        num_args = 0..=1,
        require_equals = true
    )]
    pub worktree: Option<Option<String>>,

    /// Create a tmux session for the worktree (requires --worktree; use --tmux=classic for traditional tmux)
    #[arg(
        long = "tmux",
        value_name = "mode",
        num_args = 0..=1,
        require_equals = true
    )]
    pub tmux: Option<Option<String>>,

    /// Don't save sessions to disk; they can't be resumed (only works with --print)
    #[arg(long = "no-session-persistence")]
    pub no_session_persistence: bool,

    /// When resuming, let your current sign-in continue a session started with another account or API key (--print)
    #[arg(long = "allow-account-switch")]
    pub allow_account_switch: bool,

    // -------------------------------------------------------------------------
    // Documented flags — Model
    // -------------------------------------------------------------------------
    /// Model for the current session (Claude alias like 'opus'/'sonnet'/'fable', full name, or OpenCode 'provider/model')
    #[arg(long = "model", value_name = "model")]
    pub model: Option<String>,

    /// Provider override (OpenCode-style: ant, anthropic, oai, openai, or, openrouter, gem, gemini, ollama, hf, etc.)
    #[arg(long = "provider", value_name = "provider")]
    pub provider: Option<String>,

    /// Auto-install local inference runtime (uv + venv + MLX/PyTorch) when using hf: models
    #[arg(long = "auto-install")]
    pub auto_install: bool,

    /// Extended Anthropic prompt cache TTL ("5m" default or "1h" for long idle sessions)
    #[arg(long = "cache-ttl", value_name = "TTL")]
    pub cache_ttl: Option<String>,

    /// Models to fall back to when the main model is busy or unavailable (comma-separated, in order)
    #[arg(long = "fallback-model", value_name = "model")]
    pub fallback_model: Option<String>,

    /// Effort level for the current session (low, medium, high, xhigh, max)
    #[arg(long = "effort", value_name = "level")]
    pub effort: Option<String>,

    /// Auto-compact window size (auto, or at least 100k tokens)
    #[arg(long = "autocompact", value_name = "auto|tokens")]
    pub autocompact: Option<String>,

    /// Beta headers to include in API requests (API key users only; repeatable)
    #[arg(long = "betas", value_name = "beta")]
    pub betas: Vec<String>,

    /// Maximum dollar amount to spend on API calls (only works with --print)
    #[arg(long = "max-budget-usd", value_name = "amount")]
    pub max_budget_usd: Option<f64>,

    // -------------------------------------------------------------------------
    // Documented flags — Prompt
    // -------------------------------------------------------------------------
    /// System prompt to use for the session
    #[arg(long = "system-prompt", value_name = "prompt")]
    pub system_prompt: Option<String>,

    /// Add text to the end of the default system prompt
    #[arg(long = "append-system-prompt", value_name = "prompt")]
    pub append_system_prompt: Option<String>,

    /// Record the system prompt once per conversation and reuse verbatim (on, off)
    #[arg(long = "system-prompt-snapshot", value_name = "on|off")]
    pub system_prompt_snapshot: Option<String>,

    /// Move per-machine sections from the system prompt into the first user message
    #[arg(long = "exclude-dynamic-system-prompt-sections")]
    pub exclude_dynamic_system_prompt_sections: bool,

    // -------------------------------------------------------------------------
    // Documented flags — Print / SDK
    // -------------------------------------------------------------------------
    /// Print response and exit (non-interactive mode)
    #[arg(short = 'p', long = "print")]
    pub print: bool,

    /// Input format for --print mode
    #[arg(
        long = "input-format",
        value_name = "format",
        value_enum,
        default_value_t = InputFormat::Text
    )]
    pub input_format: InputFormat,

    /// Output format for --print mode
    #[arg(
        long = "output-format",
        value_name = "format",
        value_enum,
        default_value_t = OutputFormat::Text
    )]
    pub output_format: OutputFormat,

    /// JSON Schema for structured output validation (only works with --print)
    #[arg(long = "json-schema", value_name = "schema")]
    pub json_schema: Option<String>,

    /// Include partial message chunks as they arrive (--print with --output-format=stream-json)
    #[arg(long = "include-partial-messages")]
    pub include_partial_messages: bool,

    /// Include all hook lifecycle events in the output stream (--output-format=stream-json)
    #[arg(long = "include-hook-events")]
    pub include_hook_events: bool,

    /// Re-emit user messages from stdin back on stdout (--input-format=stream-json --output-format=stream-json)
    #[arg(long = "replay-user-messages")]
    pub replay_user_messages: bool,

    /// Forward subagent text and thinking blocks with parent_tool_use_id set (--print --output-format=stream-json)
    #[arg(long = "forward-subagent-text")]
    pub forward_subagent_text: bool,

    /// Turn on prompt suggestions (true, false, 1, 0, yes, no, on, off)
    #[arg(
        long = "prompt-suggestions",
        value_name = "value",
        num_args = 0..=1,
        require_equals = true
    )]
    pub prompt_suggestions: Option<Option<String>>,

    // -------------------------------------------------------------------------
    // Documented flags — Permissions
    // -------------------------------------------------------------------------
    /// Permission mode (acceptEdits, auto, bypassPermissions, manual, dontAsk, plan)
    #[arg(long = "permission-mode", value_name = "mode")]
    pub permission_mode: Option<String>,

    /// Who answers permission prompts with --print
    #[arg(
        long = "permission-prompts",
        value_name = "target",
        value_enum,
        default_value_t = PermissionPromptTarget::Host
    )]
    pub permission_prompts: PermissionPromptTarget,

    /// Comma or space-separated list of tool names to allow (repeatable)
    #[arg(
        long = "allowedTools",
        visible_alias = "allowed-tools",
        value_name = "tools"
    )]
    pub allowed_tools: Vec<String>,

    /// Comma or space-separated list of tool names to deny (repeatable)
    #[arg(
        long = "disallowedTools",
        visible_alias = "disallowed-tools",
        value_name = "tools"
    )]
    pub disallowed_tools: Vec<String>,

    /// Built-in tools to make available: "" for none, "default", or tool names (e.g. "Bash,Edit,Read")
    #[arg(long = "tools", value_name = "tools")]
    pub tools: Option<String>,

    /// Bypass all permission checks
    #[arg(long = "dangerously-skip-permissions")]
    pub dangerously_skip_permissions: bool,

    /// Bypass permission prompts while enforcing the strict OS/WASIX sandbox policy
    #[arg(long = "safely-skip-permissions")]
    pub safely_skip_permissions: bool,

    /// Enable bypassing all permission checks as an option, without enabling it by default
    #[arg(long = "allow-dangerously-skip-permissions")]
    pub allow_dangerously_skip_permissions: bool,

    /// Restricted mode: removes code-running tools and confines file tools to working directories
    #[arg(long = "restricted")]
    pub restricted: bool,

    // -------------------------------------------------------------------------
    // Documented flags — Config
    // -------------------------------------------------------------------------
    /// Settings file path or JSON string to load more settings from
    #[arg(long = "settings", value_name = "file-or-json")]
    pub settings: Option<String>,

    /// Comma-separated list of setting sources to load (user, project, local)
    #[arg(long = "setting-sources", value_name = "sources")]
    pub setting_sources: Option<String>,

    /// More directories Kraut can access (repeatable)
    #[arg(long = "add-dir", value_name = "directory")]
    pub add_dir: Vec<PathBuf>,

    /// Load MCP servers from JSON files or strings (repeatable)
    #[arg(long = "mcp-config", value_name = "config")]
    pub mcp_config: Vec<String>,

    /// Only use built-in MCP servers and those from --mcp-config
    #[arg(long = "strict-mcp-config")]
    pub strict_mcp_config: bool,

    /// Agent for the current session (overrides the 'agent' setting)
    #[arg(long = "agent", value_name = "agent")]
    pub agent: Option<String>,

    /// JSON object or file path defining custom agents
    #[arg(long = "agents", value_name = "json-or-file")]
    pub agents: Option<String>,

    /// Load a plugin from a directory or .zip for this session only (repeatable)
    #[arg(long = "plugin-dir", value_name = "path")]
    pub plugin_dir: Vec<PathBuf>,

    /// Fetch a plugin .zip from a URL for this session only (repeatable)
    #[arg(long = "plugin-url", value_name = "url")]
    pub plugin_url: Vec<String>,

    /// Files to download at startup (format: file_id:relative_path; repeatable)
    #[arg(long = "file", value_name = "spec")]
    pub file: Vec<String>,

    /// Disable all skills and slash commands
    #[arg(long = "disable-slash-commands")]
    pub disable_slash_commands: bool,

    /// Minimal mode: skip hooks, LSP, plugin sync, auto-memory, and CLAUDE.md/KRAUT.md auto-discovery
    #[arg(long = "bare")]
    pub bare: bool,

    /// Start with all customizations disabled for troubleshooting
    #[arg(long = "safe-mode")]
    pub safe_mode: bool,

    // -------------------------------------------------------------------------
    // Documented flags — Cloud / UI
    // -------------------------------------------------------------------------
    /// Create a cloud session or attach to an existing one by session ID or URL
    #[arg(
        long = "cloud",
        value_name = "description|session_id|url",
        num_args = 0..=1,
        require_equals = true
    )]
    pub cloud: Option<Option<String>>,

    /// Create a new cloud session on the given self-hosted environment
    #[arg(long = "environment", value_name = "environment_id")]
    pub environment: Option<String>,

    /// Resume a teleport session, optionally specifying session ID or link
    #[arg(
        long = "teleport",
        value_name = "session",
        num_args = 0..=1,
        require_equals = true
    )]
    pub teleport: Option<Option<String>>,

    /// Start an interactive session with Remote Control enabled (optionally named)
    #[arg(
        long = "remote-control",
        value_name = "name",
        num_args = 0..=1,
        require_equals = true
    )]
    pub remote_control: Option<Option<String>>,

    /// Prefix for auto-generated Remote Control session names
    #[arg(long = "remote-control-session-name-prefix", value_name = "prefix")]
    pub remote_control_session_name_prefix: Option<String>,

    /// Open in the desktop app instead of the terminal
    #[arg(long = "desktop")]
    pub desktop: bool,

    /// Automatically connect to IDE on startup if exactly one valid IDE is available
    #[arg(long = "ide")]
    pub ide: bool,

    /// Turn on Claude in Chrome integration
    #[arg(long = "chrome")]
    pub chrome: bool,

    /// Turn off Claude in Chrome integration
    #[arg(long = "no-chrome")]
    pub no_chrome: bool,

    /// Turn on brief / SendUserMessage-style concise mode
    #[arg(long = "brief")]
    pub brief: bool,

    /// Render screen-reader friendly output (flat text, no decorative borders or animations)
    #[arg(long = "ax-screen-reader")]
    pub ax_screen_reader: bool,

    // -------------------------------------------------------------------------
    // Documented flags — Misc
    // -------------------------------------------------------------------------
    /// Enable debug mode with optional category filtering (e.g. --debug=hooks,mcp)
    #[arg(
        short = 'd',
        long = "debug",
        value_name = "filter",
        num_args = 0..=1,
        require_equals = true
    )]
    pub debug: Option<Option<String>>,

    /// Write debug logs to a specific file path (implicitly enables debug mode)
    #[arg(long = "debug-file", value_name = "path")]
    pub debug_file: Option<PathBuf>,

    /// Override the verbose setting
    #[arg(long = "verbose")]
    pub verbose: bool,

    /// Output the version number
    #[arg(short = 'v', long = "version", action = clap::ArgAction::Version)]
    pub version: Option<bool>,

    /// Maximum agent loop turns per prompt (hidden, matches Claude Code)
    #[arg(long = "max-turns", default_value_t = 32, hide = true)]
    pub max_turns: usize,

    /// Additional undocumented flags supported for Claude Code CLI parity (hidden from --help)
    #[command(flatten)]
    pub undocumented: Box<UndocumentedFlags>,

    /// Internal SDK / teammate / host flags (hidden from --help)
    #[command(flatten)]
    pub internal: Box<InternalFlags>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

/// Useful undocumented flags from Claude Code 2.1.358 (hidden from `--help`).
#[derive(Debug, Args, Default)]
pub struct UndocumentedFlags {
    #[arg(long = "system-prompt-file", hide = true)]
    pub system_prompt_file: Option<PathBuf>,

    #[arg(long = "append-system-prompt-file", hide = true)]
    pub append_system_prompt_file: Option<PathBuf>,

    #[arg(long = "append-subagent-system-prompt", hide = true)]
    pub append_subagent_system_prompt: Option<String>,

    #[arg(long = "append-subagent-system-prompt-file", hide = true)]
    pub append_subagent_system_prompt_file: Option<PathBuf>,

    #[arg(long = "permission-prompt-tool", hide = true)]
    pub permission_prompt_tool: Option<String>,

    /// Thinking mode: enabled, adaptive, disabled
    #[arg(long = "thinking", hide = true)]
    pub thinking: Option<String>,

    /// Thinking display: summarized, omitted, highlights
    #[arg(long = "thinking-display", hide = true)]
    pub thinking_display: Option<String>,

    #[arg(long = "max-thinking-tokens", hide = true)]
    pub max_thinking_tokens: Option<u32>,

    #[arg(long = "task-budget", hide = true)]
    pub task_budget: Option<u64>,

    #[arg(long = "advisor", hide = true)]
    pub advisor: Option<String>,

    /// Fast mode: on, off
    #[arg(long = "fast-mode", hide = true)]
    pub fast_mode: Option<String>,

    /// Proactivity level: ask, default, proactive
    #[arg(long = "proactivity", hide = true)]
    pub proactivity: Option<String>,

    #[arg(long = "prefill", hide = true)]
    pub prefill: Option<String>,

    #[arg(long = "plan-mode-instructions", hide = true)]
    pub plan_mode_instructions: Option<String>,

    #[arg(long = "init", hide = true)]
    pub init: bool,

    #[arg(long = "init-only", hide = true)]
    pub init_only: bool,

    #[arg(long = "maintenance", hide = true)]
    pub maintenance: bool,

    #[arg(long = "resume-session-at", hide = true)]
    pub resume_session_at: Option<String>,

    #[arg(
        long = "resume-drops-turn",
        num_args = 0..=1,
        require_equals = true,
        hide = true
    )]
    pub resume_drops_turn: Option<Option<String>>,

    #[arg(long = "rewind-files", hide = true)]
    pub rewind_files: Option<String>,

    #[arg(long = "channels", hide = true)]
    pub channels: Vec<String>,

    #[arg(long = "dangerously-load-development-channels", hide = true)]
    pub dangerously_load_development_channels: Vec<String>,

    #[arg(long = "plugin-dir-no-mcp", hide = true)]
    pub plugin_dir_no_mcp: Vec<PathBuf>,

    #[arg(long = "watch-artifact", hide = true)]
    pub watch_artifact: Option<String>,

    #[arg(long = "watch-artifact-no-autoreact", hide = true)]
    pub watch_artifact_no_autoreact: bool,

    #[arg(long = "teammate-mode", hide = true)]
    pub teammate_mode: Option<String>,

    #[arg(long = "include-unsupported-models", hide = true)]
    pub include_unsupported_models: bool,

    #[arg(long = "ref", hide = true)]
    pub git_ref: Option<String>,

    #[arg(long = "on-branch", hide = true)]
    pub on_branch: Option<String>,

    #[arg(long = "pool", hide = true)]
    pub pool: Option<String>,

    #[arg(long = "rc", num_args = 0..=1, require_equals = true, hide = true)]
    pub rc: Option<Option<String>>,

    #[arg(long = "enable-auto-mode", hide = true)]
    pub enable_auto_mode: bool,

    #[arg(long = "debug-to-stderr", hide = true)]
    pub debug_to_stderr: bool,
}

/// Internal SDK / teammate / host flags from Claude Code 2.1.358 (hidden from `--help`).
#[derive(Debug, Args, Default)]
pub struct InternalFlags {
    #[arg(long = "agent-id", hide = true)]
    pub agent_id: Option<String>,

    #[arg(long = "agent-name", hide = true)]
    pub agent_name: Option<String>,

    #[arg(long = "agent-color", hide = true)]
    pub agent_color: Option<String>,

    #[arg(long = "agent-type", hide = true)]
    pub agent_type: Option<String>,

    #[arg(long = "team-name", hide = true)]
    pub team_name: Option<String>,

    #[arg(long = "plan-mode-required", hide = true)]
    pub plan_mode_required: bool,

    #[arg(long = "parent-session-id", hide = true)]
    pub parent_session_id: Option<String>,

    #[arg(long = "lead-shell-folder", hide = true)]
    pub lead_shell_folder: Option<PathBuf>,

    #[arg(long = "lead-verify-key", hide = true)]
    pub lead_verify_key: Option<String>,

    #[arg(long = "inherit-permission-mode", hide = true)]
    pub inherit_permission_mode: Option<String>,

    #[arg(long = "agents-view-if-allowed", hide = true)]
    pub agents_view_if_allowed: bool,

    #[arg(long = "allow-other-models", hide = true)]
    pub allow_other_models: bool,

    #[arg(long = "attach-serve", hide = true)]
    pub attach_serve: bool,

    #[arg(long = "await-claim", hide = true)]
    pub await_claim: bool,

    #[arg(long = "await-initialize", hide = true)]
    pub await_initialize: bool,

    #[arg(long = "initialize-fields", hide = true)]
    pub initialize_fields: Option<String>,

    #[arg(long = "checkout-stand-in", hide = true)]
    pub checkout_stand_in: Option<String>,

    #[arg(long = "stand-in-rules-from-checkout", hide = true)]
    pub stand_in_rules_from_checkout: bool,

    #[arg(long = "client-data-url", hide = true)]
    pub client_data_url: Option<String>,

    #[arg(long = "correlation-id", hide = true)]
    pub correlation_id: Option<String>,

    #[arg(long = "workload", hide = true)]
    pub workload: Option<String>,

    #[arg(long = "metadata", hide = true)]
    pub metadata: Option<String>,

    #[arg(long = "sdk-url", hide = true)]
    pub sdk_url: Option<String>,

    #[arg(long = "session-mirror", hide = true)]
    pub session_mirror: bool,

    #[arg(long = "session-began-as-copy", hide = true)]
    pub session_began_as_copy: bool,

    #[arg(long = "reply-on-resume", hide = true)]
    pub reply_on_resume: bool,

    #[arg(long = "messaging-socket-path", hide = true)]
    pub messaging_socket_path: Option<PathBuf>,

    #[arg(long = "launch-model-request", hide = true)]
    pub launch_model_request: Option<String>,

    #[arg(long = "deep-link-origin", hide = true)]
    pub deep_link_origin: Option<String>,

    #[arg(long = "deep-link-repo", hide = true)]
    pub deep_link_repo: Option<String>,

    #[arg(long = "deep-link-cwd-b64", hide = true)]
    pub deep_link_cwd_b64: Option<String>,

    #[arg(long = "deep-link-last-fetch", hide = true)]
    pub deep_link_last_fetch: Option<String>,

    #[arg(long = "prefill-b64", hide = true)]
    pub prefill_b64: Option<String>,

    #[arg(long = "enable-auth-status", hide = true)]
    pub enable_auth_status: bool,

    #[arg(long = "host-auth-is-org-sign-in", hide = true)]
    pub host_auth_is_org_sign_in: bool,

    #[arg(long = "ignore-persisted-trust", hide = true)]
    pub ignore_persisted_trust: bool,

    #[arg(long = "managed-settings", hide = true)]
    pub managed_settings: Option<String>,

    #[arg(long = "managed-settings-in-initialize", hide = true)]
    pub managed_settings_in_initialize: bool,

    #[arg(long = "instruction-dirs", hide = true)]
    pub instruction_dirs: Vec<PathBuf>,

    #[arg(long = "project-config-root", hide = true)]
    pub project_config_root: Option<PathBuf>,

    #[arg(long = "tree-ready-file", hide = true)]
    pub tree_ready_file: Option<PathBuf>,

    #[arg(long = "forward-home-settings", hide = true)]
    pub forward_home_settings: bool,

    #[arg(long = "hold-repository-while-parked", hide = true)]
    pub hold_repository_while_parked: bool,

    #[arg(long = "runner-declares", hide = true)]
    pub runner_declares: Option<String>,

    #[arg(long = "self-hosted-runner-wizard", hide = true)]
    pub self_hosted_runner_wizard: bool,

    #[arg(long = "remote", num_args = 0..=1, require_equals = true, hide = true)]
    pub remote: Option<Option<String>>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Let Kraut Code run a moved or newly installed program (with no path, list what changed)
    AcceptProgram {
        /// Path to the moved or newly installed program
        path: Option<PathBuf>,
    },
    /// Manage background agents
    Agents(AgentsArgs),
    /// Open a background session in this terminal
    Attach {
        /// Session ID or partial name
        id: String,
    },
    /// Manage authentication
    Auth {
        #[command(subcommand)]
        command: Option<AuthCommands>,
    },
    /// Inspect or reset auto mode configuration
    AutoMode {
        #[command(subcommand)]
        command: AutoModeCommands,
    },
    /// Check the health of your Kraut Code / Claude Code installation
    Doctor,
    /// Run the enterprise auth/telemetry gateway
    Gateway {
        /// Run these checks and exit without starting (available: config)
        #[arg(long = "check", num_args = 1..)]
        check: Vec<String>,
        /// Path to gateway YAML config
        #[arg(long = "config")]
        config: Option<PathBuf>,
    },
    /// Import config from another AI coding agent (codex, gemini, cursor, opencode)
    Import {
        /// Which agent to import from (codex, gemini, cursor, opencode)
        source: Option<String>,
        /// Show what would be imported without writing anything
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Skip the interactive picker (optionally pass --yes=<digest>)
        #[arg(long = "yes", num_args = 0..=1, require_equals = true)]
        yes: Option<Option<String>>,
    },
    /// Install the native build (stable, latest, or a version number)
    Install {
        /// Version target (stable, latest, or version number)
        target: Option<String>,
        /// Install even if already installed
        #[arg(long = "force")]
        force: bool,
    },
    /// Print a background session's recent terminal output
    Logs {
        /// Session ID or partial name
        id: String,
    },
    /// Configure and manage MCP servers
    Mcp {
        #[command(subcommand)]
        command: Option<McpCommands>,
    },
    /// Manage plugins
    #[command(visible_alias = "plugins")]
    Plugin {
        #[command(subcommand)]
        command: PluginCommands,
    },
    /// Show persisted local usage & cost statistics from ~/.kraut/usage.jsonl
    Usage {
        /// Run deterministic retro cost analysis over local JSONL sessions
        #[arg(long = "retro")]
        retro: bool,
        /// Max sessions to scan for --retro
        #[arg(long = "max-sessions", default_value_t = 40)]
        max_sessions: usize,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },

    /// Manage built-in local inference engine (Unsloth-style installer & server for hf: models)
    Engine {
        #[command(subcommand)]
        command: EngineCommands,
    },

    /// Launch the minimal CPU-only Azul desktop GUI (unified sessions & archive hub)
    Gui,

    /// Back up unpacked sessions (one session = one folder + deduplicated media/) to a private GitHub/GitLab repo, verify push, then optionally delete locally
    Backup {
        /// Private repository name to create/reuse
        #[arg(long = "repo", default_value = "kraut-session-archive")]
        repo: String,
        /// Git host CLI to use (auto, github, gitlab)
        #[arg(long = "host", default_value = "auto")]
        host: String,
        /// Filter by source (claude, antigravity, gemini, codex, opencode)
        #[arg(long = "source")]
        source: Option<String>,
        /// Back up only the session matching this ID prefix
        #[arg(long = "id")]
        id: Option<String>,
        /// Only include sessions at least this large (in MiB)
        #[arg(long = "min-size", value_name = "MB")]
        min_size_mb: Option<u64>,
        /// Interactively choose which sessions to back up
        #[arg(long = "pick")]
        pick: bool,
        /// Delete each local session ONLY after remote push HEAD is verified
        #[arg(long = "delete-local")]
        delete_local: bool,
        /// Preview what would be backed up and freed without creating a repo or deleting
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Output JSON
        #[arg(long = "json")]
        json: bool,
    },

    /// Archive / back up local sessions (Claude, Antigravity, Gemini, Codex, OpenCode) to .zip with base64 image extraction
    Archive {
        /// List discovered sessions & disk usage without creating an archive
        #[arg(long = "list")]
        list: bool,
        /// Filter by source (claude, antigravity, gemini, codex, opencode)
        #[arg(long = "source")]
        source: Option<String>,
        /// Archive only the session matching this ID prefix
        #[arg(long = "id")]
        id: Option<String>,
        /// Only include sessions at least this large (in MiB)
        #[arg(long = "min-size", value_name = "MB")]
        min_size_mb: Option<u64>,
        /// Max rows to show with --list (default: all)
        #[arg(long = "limit")]
        limit: Option<usize>,
        /// Interactively choose which sessions to archive
        #[arg(long = "pick")]
        pick: bool,
        /// Output .zip path (defaults to Google Drive sync folder or ~/.kraut/archives/)
        #[arg(long = "out")]
        out: Option<PathBuf>,
        /// Keep base64 image blobs inline instead of extracting deduplicated media/ files
        #[arg(long = "no-extract-images")]
        no_extract_images: bool,
        /// Output JSON
        #[arg(long = "json")]
        json: bool,
        /// Upload the created archive .zip to your configured Azlin Drive (S3 via azlin-cloud-kit)
        #[arg(long = "azlin")]
        azlin: bool,
        /// Target Azlin S3 bucket (overrides AZLIN_S3_BUCKET)
        #[arg(long = "azlin-bucket", env = "AZLIN_S3_BUCKET")]
        azlin_bucket: Option<String>,
        /// S3 region for Azlin Drive SigV4 upload
        #[arg(long = "azlin-region", default_value = "auto")]
        azlin_region: String,
    },

    /// Delete a project's stored data from this computer only
    Purge {
        /// Project path to purge (defaults to current directory)
        path: Option<PathBuf>,
        /// Delete data for every project (can't be used with [path])
        #[arg(long = "all")]
        all: bool,
        /// List what would be deleted without deleting anything
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Ask before deleting each item
        #[arg(short = 'i', long = "interactive")]
        interactive: bool,
        /// Skip confirmation prompt
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// Restart a background session, or all of them with --all
    Respawn {
        /// Session ID
        id: Option<String>,
        /// Restart all background sessions
        #[arg(long = "all")]
        all: bool,
    },
    /// Remove a background session from the list and delete its worktree
    Rm {
        /// Session ID
        id: String,
        /// Discard unpushed commits (<commit>@<worktree-id>)
        #[arg(long = "discard-unpushed")]
        discard_unpushed: Option<String>,
        /// Force-remove the worktree directory (<worktree-id>)
        #[arg(long = "force-remove-worktree")]
        force_remove_worktree: Option<String>,
    },
    /// Set up a long-lived authentication token
    SetupToken,
    /// Stop a background session (its conversation is kept)
    #[command(visible_alias = "kill")]
    Stop {
        /// Session ID
        id: String,
    },
    /// Run a cloud-hosted multi-agent code review of the current branch or PR
    Ultrareview {
        /// PR number or base branch
        target: Option<String>,
        /// Print the raw JSON payload instead of formatted findings
        #[arg(long = "json")]
        json: bool,
        /// Don't post findings to the PR (default)
        #[arg(long = "no-post")]
        no_post: bool,
        /// Post the finished review's findings to the PR
        #[arg(long = "post")]
        post: bool,
        /// Maximum minutes to wait for the review to finish
        #[arg(long = "timeout")]
        timeout: Option<u64>,
        /// Trust the current folder for this run only
        #[arg(long = "trust-workspace")]
        trust_workspace: bool,
    },
    /// Check for updates and install if available
    #[command(visible_alias = "upgrade")]
    Update {
        /// Check for a newer version without downloading or installing
        #[arg(long = "check")]
        check: bool,
        /// Roll back to the previous binary (<exe>.prev)
        #[arg(long = "rollback")]
        rollback: bool,
        /// Install a specific release tag (e.g. v0.1.4)
        #[arg(long = "version")]
        version: Option<String>,
        /// Allow SHA-256-only install while no compiled-in root signing key is pinned
        #[arg(long = "allow-unsigned")]
        allow_unsigned: bool,
        /// Force downloading the CLI-only archive instead of the unified GUI binary
        #[arg(long = "no-gui")]
        no_gui: bool,
        /// Verify a signed Azul-compatible release manifest (used by scripts/sign-release.sh)
        #[arg(long = "verify-manifest", num_args = 3, value_names = ["MANIFEST", "ARTIFACT", "ROOT_PUB"])]
        verify_manifest: Option<Vec<PathBuf>>,
        /// Expected app ID for --verify-manifest
        #[arg(long = "app", default_value = "kraut")]
        app: String,
        /// Expected platform (<os>-<arch>) for --verify-manifest
        #[arg(long = "platform")]
        platform: Option<String>,
    },
    /// Package and deploy a folder/site to an azproxy network (delegates to `azproxy deploy`)
    Ship {
        /// Folder to package and deploy (default: current directory)
        #[arg(default_value = ".")]
        folder: PathBuf,
        /// Target site host name (e.g. app.example.org)
        #[arg(long = "site")]
        site: String,
        /// Target azproxy network name
        #[arg(long = "network", env = "KRAUT_AZPROXY_NETWORK")]
        network: Option<String>,
        /// Single azproxy server name (alternative to --network)
        #[arg(long = "proxy")]
        proxy: Option<String>,
        /// Rollout share percentage (0..=100; 0 stages without sending live traffic)
        #[arg(long = "percent")]
        percent: Option<u8>,
        /// Request a Let's Encrypt certificate via azproxy --acme
        #[arg(long = "acme")]
        acme: bool,
        /// Print the azproxy command without executing it
        #[arg(long = "dry-run")]
        dry_run: bool,
    },
    /// Read .docx/.odt/.xlsx/.html as Markdown, or export to .docx/.pdf
    Doc {
        /// Input file path (.docx, .odt, .xlsx, .html, or .md with --to-docx)
        input: PathBuf,
        /// Export the input Markdown file as a real .docx at this path
        #[arg(long = "to-docx")]
        to_docx: Option<PathBuf>,
        /// Export the input HTML file as a PDF at this path (requires GUI/PDF build)
        #[arg(long = "to-pdf")]
        to_pdf: Option<PathBuf>,
    },
    /// Post-quantum release signing & verification (Azul azlin-crypto: Suite 4 root + Suite 3 signing)
    Sign {
        #[command(subcommand)]
        command: SignCommands,
    },
    /// Browse built-in offline Markdown user documentation
    Docs {
        /// Topic slug, 1-based number, or search term (omit to list all guides)
        topic: Option<String>,
        /// Print raw Markdown without terminal ANSI styling
        #[arg(long = "raw")]
        raw: bool,
    },

    // -------------------------------------------------------------------------
    // Hidden subcommands (parity with Claude Code 2.1.358)
    // -------------------------------------------------------------------------
    #[command(hide = true, aliases = ["rc", "remote"])]
    RemoteControl(RemoteControlArgs),

    #[command(hide = true)]
    Daemon {
        #[command(subcommand)]
        command: Option<DaemonCommands>,
        #[arg(long = "json-path")]
        json_path: Option<PathBuf>,
        #[arg(long = "log-file")]
        log_file: Option<PathBuf>,
    },

    #[command(hide = true)]
    SelfHostedRunner(SelfHostedRunnerArgs),

    #[command(hide = true)]
    Project {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    // -------------------------------------------------------------------------
    // Kraut / OpenCode extras
    // -------------------------------------------------------------------------
    /// List sessions compatible with Claude Code / mini-cc
    Sessions {
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
    /// Replay a JSON UI script ({"op":"mount",...}) to render deterministic TXT/SVG screenshots
    UiRender {
        /// Path to the JSON UI script file
        #[arg(long = "script")]
        script: PathBuf,
    },
    /// Print merged settings JSON resolved from ~/.claude, .claude, ~/.kraut, .kraut
    Config {
        /// Print only loaded settings file paths
        #[arg(long = "path")]
        path: bool,
    },
    /// List configured and built-in providers grouped by category with privacy & setup details
    #[command(after_help = "\
Examples:
  kraut providers                       Show all 27 built-in + custom providers
  kraut providers --category private    Only Private / ZDR / EU / TEE / Abliterated
  kraut providers --category local      Only Local offline engines (ollama, lmstudio, hf)
  kraut providers info venice           Full setup guide, keyring command & example models
  kraut providers info hetzner          EU / GDPR Hetzner AI setup card
  kraut providers info hf               Built-in local HuggingFace / MLX engine guide")]
    Providers {
        /// Filter by category (frontier, local, private, cloud)
        #[arg(long = "category", value_name = "CATEGORY")]
        category: Option<String>,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
        #[command(subcommand)]
        command: Option<ProviderCommands>,
    },
    /// List available models (supports OpenCode-style provider:model IDs, pricing & rankings)
    Models {
        /// Filter models by provider name
        #[arg(long = "provider")]
        provider: Option<String>,
        /// Show benchmark strength rankings used by `auto:` model pools
        #[arg(long = "rankings")]
        rankings: bool,
        /// Refresh live pricing cache from https://models.dev/api.json
        #[arg(long = "refresh-pricing")]
        refresh_pricing: bool,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
}

#[derive(Debug, Args)]
pub struct AgentsArgs {
    /// Another directory to access in dispatched sessions (repeatable)
    #[arg(long = "add-dir")]
    pub add_dir: Vec<PathBuf>,
    /// Default agent for dispatched sessions
    #[arg(long = "agent")]
    pub agent: Option<String>,
    /// With --json: also include completed background sessions
    #[arg(long = "all")]
    pub all: bool,
    /// Make bypass-permissions mode available without defaulting to it
    #[arg(long = "allow-dangerously-skip-permissions")]
    pub allow_dangerously_skip_permissions: bool,
    /// Show only background sessions started under <path>
    #[arg(long = "cwd")]
    pub cwd: Option<PathBuf>,
    /// Alias for --permission-mode bypassPermissions
    #[arg(long = "dangerously-skip-permissions")]
    pub dangerously_skip_permissions: bool,
    /// Default effort level for dispatched sessions
    #[arg(long = "effort")]
    pub effort: Option<String>,
    /// Print active sessions as a JSON array and exit
    #[arg(long = "json")]
    pub json: bool,
    /// MCP server configuration to apply to dispatched sessions (repeatable)
    #[arg(long = "mcp-config")]
    pub mcp_config: Vec<String>,
    /// Default model for dispatched sessions
    #[arg(long = "model")]
    pub model: Option<String>,
    /// Default permission mode for dispatched sessions
    #[arg(long = "permission-mode")]
    pub permission_mode: Option<String>,
    /// Load plugins from this directory (repeatable)
    #[arg(long = "plugin-dir")]
    pub plugin_dir: Vec<PathBuf>,
    /// Start dispatched sessions in restricted mode
    #[arg(long = "restricted")]
    pub restricted: bool,
    /// Comma-separated list of setting sources to load (user, project, local)
    #[arg(long = "setting-sources")]
    pub setting_sources: Option<String>,
    /// Settings file or JSON string to apply
    #[arg(long = "settings")]
    pub settings: Option<String>,
    /// Only use built-in MCP servers and those from --mcp-config
    #[arg(long = "strict-mcp-config")]
    pub strict_mcp_config: bool,
}

#[derive(Debug, Subcommand)]
pub enum ProviderCommands {
    /// Show detailed setup instructions, privacy notes, aliases & example commands for a provider
    Info {
        /// Provider ID or alias (e.g. venice, hetzner, zai, hf, ollama, ant, tinfoil)
        provider: String,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum EngineCommands {
    /// Show hardware diagnostics and local engine status
    Status,
    /// Print Unsloth-style hardware & dependency diagnostics
    Diag,
    /// Install/update ~/.kraut/runtime/venv (uv + MLX or PyTorch)
    Install,
    /// Start the managed OpenAI-compatible server for a HuggingFace model (e.g. hf:gemma)
    Start {
        /// Model alias or HuggingFace repo (e.g. gemma, qwen3-8b, google/gemma-3-4b-it)
        model: String,
        /// Auto-install runtime if missing
        #[arg(long = "auto-install")]
        auto_install: bool,
    },
    /// Stop the managed local inference server
    Stop,
}

#[derive(Debug, Subcommand)]
pub enum AuthCommands {
    /// Sign in or store an API key in the OS keyring
    Login {
        /// Provider ID or alias (auto-detected from key prefix when omitted)
        #[arg(long = "provider")]
        provider: Option<String>,
        /// API key to store in OS keyring (auto-detects provider from prefix, e.g. sk-ant-)
        #[arg(long = "key")]
        key: Option<String>,
        /// Optional key label for storing multiple keys per provider
        #[arg(long = "label")]
        label: Option<String>,
        /// Use Claude subscription (default)
        #[arg(long = "claudeai")]
        claudeai: bool,
        /// Use Anthropic Console (API usage billing)
        #[arg(long = "console")]
        console: bool,
        /// Fill in the email address on the login page
        #[arg(long = "email")]
        email: Option<String>,
        /// Log in with SSO
        #[arg(long = "sso")]
        sso: bool,
    },
    /// Remove a stored API key from the OS keyring
    Logout {
        /// Provider ID or alias to remove (default: anthropic)
        #[arg(long = "provider", default_value = "anthropic")]
        provider: String,
    },
    /// Scan keyring keys, detect loose plaintext keys, and flag stale or mismatched keys
    Scan {
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
    /// Import a loose plaintext key (env/file) into the OS keyring with provider auto-detection
    Import {
        /// Source to import (e.g. env:ANTHROPIC_API_KEY, file:~/.config/kraut/key)
        #[arg(long = "source")]
        source: Option<String>,
        /// Override auto-detected provider
        #[arg(long = "provider")]
        provider: Option<String>,
        /// Delete the plaintext key file after safely storing it in the OS keyring
        #[arg(long = "remove-file")]
        remove_file: bool,
    },
    /// Remove keys marked stale/invalid from the OS keyring
    Prune {
        /// Preview which stale keys would be removed without deleting
        #[arg(long = "dry-run")]
        dry_run: bool,
    },
    /// Show authentication status
    Status {
        /// Output as JSON (default)
        #[arg(long = "json")]
        json: bool,
        /// Output as plain text
        #[arg(long = "text")]
        text: bool,
    },
    /// Mint a Venice AI API key using an EVM Web3 wallet signature (VVV/DIEM on Base)
    Web3Login {
        /// Provider (currently supports 'venice')
        #[arg(long = "provider", default_value = "venice")]
        provider: String,
        /// 0x-prefixed EVM wallet address holding staked VVV/DIEM
        #[arg(long = "address")]
        address: String,
        /// Optional pre-signed EIP-191 signature (skips local signer lookup)
        #[arg(long = "signature")]
        signature: Option<String>,
        /// Challenge token from a prior step (when supplying --signature manually)
        #[arg(long = "token")]
        token: Option<String>,
        /// Label/description for the minted API key
        #[arg(long = "description", default_value = "Kraut Code CLI")]
        description: String,
    },
    /// View or update local x402 USDC spend caps (6-decimal micro ledger)
    X402Budget {
        /// New calendar-month cap in USD/USDC (e.g. 5 or 10.50)
        #[arg(long = "monthly-usd")]
        monthly_usd: Option<String>,
        /// New per-query cap in USD/USDC (e.g. 0.05)
        #[arg(long = "max-query-usd")]
        max_query_usd: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum AutoModeCommands {
    /// Print the auto mode config in use as JSON
    Config,
    /// Get AI feedback on your custom auto mode rules
    Critique {
        /// Model to use
        #[arg(long = "model")]
        model: Option<String>,
    },
    /// Print the default auto mode environment, allow, soft_deny, and hard_deny rules as JSON
    Defaults {
        /// Show only rules whose label starts with this prefix (case-insensitive)
        #[arg(long = "label")]
        label: Option<String>,
    },
    /// Reset auto mode to its defaults by removing the autoMode section from user settings
    Reset {
        /// Skip the confirmation prompt
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum McpCommands {
    /// Add an MCP server
    Add {
        /// Fixed port for OAuth callback
        #[arg(long = "callback-port")]
        callback_port: Option<u16>,
        /// OAuth client ID for HTTP/SSE servers
        #[arg(long = "client-id")]
        client_id: Option<String>,
        /// Prompt for OAuth client secret (or set MCP_CLIENT_SECRET env var)
        #[arg(long = "client-secret")]
        client_secret: bool,
        /// Set environment variables (e.g. -e KEY=value)
        #[arg(short = 'e', long = "env")]
        env: Vec<String>,
        /// Set headers for HTTP/SSE servers (e.g. -H "X-Api-Key: abc123")
        #[arg(short = 'H', long = "header")]
        header: Vec<String>,
        /// Configuration scope (local, user, or project)
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Transport type (stdio, sse, http). Defaults to stdio.
        #[arg(short = 't', long = "transport")]
        transport: Option<String>,
        /// Add the server to claude.ai as a connector
        #[arg(long = "web")]
        web: bool,
        /// Server name
        name: String,
        /// Command or URL
        command_or_url: String,
        /// Arguments passed to the MCP server command
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Add an MCP server (stdio, SSE, HTTP, or WebSocket) with a JSON string, or - for stdin
    AddJson {
        /// Prompt for OAuth client secret
        #[arg(long = "client-secret")]
        client_secret: bool,
        /// Configuration scope (local, user, or project)
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Server name
        name: String,
        /// JSON string, or "-" to read from stdin
        json: String,
    },
    /// Import MCP servers from Claude Desktop (Mac and WSL only)
    AddFromClaudeDesktop {
        /// Configuration scope (local, user, or project)
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
    },
    /// Get details about an MCP server
    Get {
        /// Server name
        name: String,
    },
    /// List configured MCP servers
    List,
    /// Authenticate with an MCP server
    Login {
        /// Server name
        name: String,
        /// Print the authorization URL instead of opening a browser
        #[arg(long = "no-browser")]
        no_browser: bool,
    },
    /// Clear stored OAuth credentials for an MCP server
    Logout {
        /// Server name
        name: String,
    },
    /// Remove an MCP server
    Remove {
        /// Server name
        name: String,
        /// Configuration scope (local, user, or project)
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
    },
    /// Reset all approved and rejected project-scoped (.mcp.json) servers
    ResetProjectChoices,
    /// Start the MCP server
    Serve {
        /// Enable debug mode
        #[arg(short = 'd', long = "debug")]
        debug: bool,
        /// Override the verbose setting
        #[arg(long = "verbose")]
        verbose: bool,
    },
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
pub enum PluginCommands {
    /// Show a plugin's options and which are unset, or save values from stdin
    Configure {
        /// Plugin name or id
        plugin: String,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
        /// Read option values from stdin as JSON
        #[arg(long = "values-stdin")]
        values_stdin: bool,
    },
    /// Show a plugin's component inventory and projected token cost
    Details {
        /// Plugin name
        name: String,
    },
    /// Disable an enabled plugin
    Disable {
        /// Plugin name
        plugin: Option<String>,
        /// Disable all enabled plugins
        #[arg(short = 'a', long = "all")]
        all: bool,
        /// Output JSON result
        #[arg(long = "json")]
        json: bool,
        /// Installation scope: user, project, local
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
    },
    /// Enable a disabled plugin
    Enable {
        /// Plugin name
        plugin: String,
        /// Output JSON result
        #[arg(long = "json")]
        json: bool,
        /// Installation scope: user, project, local
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
    },
    /// Run eval cases against a plugin and report scored results
    Eval(PluginEvalArgs),
    /// Scaffold a new plugin
    #[command(alias = "new")]
    Init {
        /// Plugin name
        name: String,
        /// Author name
        #[arg(long = "author")]
        author: Option<String>,
        /// Author email
        #[arg(long = "author-email")]
        author_email: Option<String>,
        /// Manifest description
        #[arg(long = "description")]
        description: Option<String>,
        /// Overwrite an existing .claude-plugin/ at the target
        #[arg(short = 'f', long = "force")]
        force: bool,
        /// Components to scaffold: skills, agents, hooks, mcp, lsp, output-style, channel
        #[arg(long = "with", num_args = 1..)]
        with: Vec<String>,
    },
    /// Install a plugin from available marketplaces
    #[command(alias = "i")]
    Install {
        /// Plugin name (or plugin@marketplace)
        plugin: String,
        /// Accept a marketplace-declared command by sha256
        #[arg(long = "accept-command")]
        accept_command: Option<String>,
        /// Set a userConfig option (key=value; repeatable)
        #[arg(long = "config")]
        config: Vec<String>,
        /// Output JSON result
        #[arg(long = "json")]
        json: bool,
        /// Install from marketplace source
        #[arg(long = "marketplace")]
        marketplace: Option<String>,
        /// Installation scope: user, project, local
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Accept displayed marketplace command without confirmation
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// List installed plugins
    List {
        /// Include available plugins from marketplaces (requires --json)
        #[arg(long = "available")]
        available: bool,
        /// Measure saved data directory size (requires --json)
        #[arg(
            long = "data-size",
            value_name = "plugin",
            num_args = 0..=1,
            require_equals = true
        )]
        data_size: Option<Option<String>>,
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
    /// Manage plugin marketplaces
    Marketplace {
        #[command(subcommand)]
        command: MarketplaceCommands,
    },
    /// Remove auto-installed dependencies that are no longer needed
    #[command(alias = "autoremove")]
    Prune {
        /// List what would be removed without removing
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Prune at scope: user, project, local
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Skip the confirmation prompt
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// Restore options and secrets set aside when a marketplace replaced another source
    RestoreSetAside {
        /// Plugin id
        plugin: String,
        /// Delete what is set aside instead of restoring it
        #[arg(long = "discard")]
        discard: bool,
    },
    /// Create a {name}--v{version} git tag for a plugin release
    Tag {
        /// Plugin path
        path: Option<PathBuf>,
        /// Print what would be tagged without creating it
        #[arg(long = "dry-run")]
        dry_run: bool,
        /// Skip dirty-working-tree and tag-already-exists checks
        #[arg(short = 'f', long = "force")]
        force: bool,
        /// Tag annotation message
        #[arg(short = 'm', long = "message")]
        message: Option<String>,
        /// Push the tag to --remote after creating it
        #[arg(long = "push")]
        push: bool,
        /// Remote to push to with --push
        #[arg(long = "remote")]
        remote: Option<String>,
    },
    /// Run a plugin/mod's tests
    Test {
        /// Folder containing tests (defaults to current directory)
        dir: Option<PathBuf>,
    },
    /// Uninstall an installed plugin
    #[command(alias = "remove")]
    Uninstall {
        /// Plugin name
        plugin: String,
        /// Output JSON result
        #[arg(long = "json")]
        json: bool,
        /// Preserve the plugin's persistent data directory
        #[arg(long = "keep-data")]
        keep_data: bool,
        /// Also remove auto-installed dependencies
        #[arg(long = "prune")]
        prune: bool,
        /// Uninstall from scope: user, project, local
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Skip --prune confirmation prompt
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// Update a plugin to the latest version
    Update {
        /// Plugin name
        plugin: String,
        /// Accept a marketplace-declared command by sha256
        #[arg(long = "accept-command")]
        accept_command: Option<String>,
        /// Output JSON result
        #[arg(long = "json")]
        json: bool,
        /// Installation scope: user, project, local, managed
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
        /// Accept displayed marketplace command without confirmation
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// Validate a plugin or marketplace manifest
    Validate {
        /// Path to plugin, marketplace manifest, or directory
        path: PathBuf,
        /// Output the validation report as JSON
        #[arg(long = "json")]
        json: bool,
        /// Also validate against a submission profile (e.g. directory)
        #[arg(long = "profile")]
        profile: Option<String>,
        /// Treat warnings as errors (exit 1)
        #[arg(long = "strict")]
        strict: bool,
    },
}

#[derive(Debug, Args)]
pub struct PluginEvalArgs {
    #[command(subcommand)]
    pub command: Option<PluginEvalCommands>,
    /// Target path, plugin name, or plugin@marketplace id
    pub target: Option<String>,
    /// Ablation mode (none | with-without)
    #[arg(long = "ablation")]
    pub ablation: Option<String>,
    /// Also start the plugin's real MCP servers with --mocks record
    #[arg(long = "allow-real-servers")]
    pub allow_real_servers: bool,
    /// Operator grant for gated tools
    #[arg(long = "allow-tools")]
    pub allow_tools: Vec<String>,
    /// Filter cases by name glob
    #[arg(long = "case")]
    pub case: Option<String>,
    /// Concurrent agent runs (1-8)
    #[arg(short = 'j', long = "concurrency")]
    pub concurrency: Option<usize>,
    /// Built-in tools to keep disabled in every case
    #[arg(long = "disallow-tools")]
    pub disallow_tools: Vec<String>,
    /// Directory name holding eval cases
    #[arg(long = "eval-dir")]
    pub eval_dir: Option<PathBuf>,
    /// Print full run result as JSON or write to file
    #[arg(long = "json", num_args = 0..=1, require_equals = true)]
    pub json: Option<Option<PathBuf>>,
    /// Override LLM-grader model
    #[arg(long = "judge-model")]
    pub judge_model: Option<String>,
    /// Keep scaffold directories for debugging
    #[arg(long = "keep-temp")]
    pub keep_temp: bool,
    /// Hard cost ceiling in USD
    #[arg(long = "max-cost-usd")]
    pub max_cost_usd: Option<f64>,
    /// Mock stand-in mode for MCP servers (record | off)
    #[arg(long = "mocks")]
    pub mocks: Option<String>,
    /// Override model for all cases
    #[arg(long = "model")]
    pub model: Option<String>,
    /// Keep HTML report local only
    #[arg(long = "no-publish")]
    pub no_publish: bool,
    /// Explicitly skip scaffold_script
    #[arg(long = "no-scaffold")]
    pub no_scaffold: bool,
    /// Directory for aggregate-result.json
    #[arg(long = "output-dir")]
    pub output_dir: Option<PathBuf>,
    /// Require publishing report
    #[arg(long = "publish-report")]
    pub publish_report: bool,
    /// Path for self-contained HTML report
    #[arg(long = "report")]
    pub report: Option<PathBuf>,
    /// Override per-case runs
    #[arg(long = "runs")]
    pub runs: Option<usize>,
    /// Run each case's scaffold_script
    #[arg(long = "scaffold")]
    pub scaffold: bool,
    /// Filter cases by tag (repeatable)
    #[arg(long = "tag")]
    pub tag: Vec<String>,
    /// Exit 1 if any case score is below this threshold
    #[arg(long = "threshold")]
    pub threshold: Option<f64>,
    /// Skip first-run trust prompt
    #[arg(long = "trust-plugin")]
    pub trust_plugin: bool,
    /// Log per-message trace events
    #[arg(long = "verbose")]
    pub verbose: bool,
}

#[derive(Debug, Subcommand)]
pub enum PluginEvalCommands {
    /// Author an eval suite under the eval dir
    Init {
        /// Case or suite name
        name: Option<String>,
        /// Scaffold a blank single-case template
        #[arg(long = "bare")]
        bare: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum MarketplaceCommands {
    /// Add a marketplace from a URL, path, or GitHub repo
    Add {
        /// Marketplace source
        source: String,
        /// Add the hosted marketplace by name
        #[arg(long = "claudeai")]
        claudeai: bool,
        /// Output JSON result line
        #[arg(long = "json")]
        json: bool,
        /// Scope: user, project, local
        #[arg(long = "scope")]
        scope: Option<String>,
        /// Limit checkout to specific directories via git sparse-checkout
        #[arg(long = "sparse", num_args = 1..)]
        sparse: Vec<String>,
    },
    /// List all configured marketplaces
    List {
        /// Output as JSON
        #[arg(long = "json")]
        json: bool,
    },
    /// Remove a configured marketplace
    #[command(alias = "rm")]
    Remove {
        /// Marketplace name
        name: String,
        /// Output JSON result line
        #[arg(long = "json")]
        json: bool,
        /// Remove from a specific scope: user, project, local
        #[arg(long = "scope")]
        scope: Option<String>,
    },
    /// Update marketplace(s) from their source
    Update {
        /// Marketplace name (updates all if omitted)
        name: Option<String>,
        /// Output JSON result line
        #[arg(long = "json")]
        json: bool,
    },
}

#[derive(Debug, Args)]
pub struct RemoteControlArgs {
    #[arg(long = "name")]
    pub name: Option<String>,
    #[arg(long = "remote-control-session-name-prefix")]
    pub remote_control_session_name_prefix: Option<String>,
    #[arg(short = 'c', long = "continue")]
    pub continue_session: bool,
    #[arg(long = "session-id")]
    pub session_id: Option<String>,
    #[arg(long = "permission-mode")]
    pub permission_mode: Option<String>,
    #[arg(long = "settings")]
    pub settings: Option<PathBuf>,
    #[arg(long = "chrome")]
    pub chrome: bool,
    #[arg(long = "no-chrome")]
    pub no_chrome: bool,
    #[arg(
        short = 'd',
        long = "debug",
        num_args = 0..=1,
        require_equals = true
    )]
    pub debug: Option<Option<String>>,
    #[arg(long = "debug-file")]
    pub debug_file: Option<PathBuf>,
    #[arg(short = 'v', long = "verbose")]
    pub verbose: bool,
    #[arg(long = "spawn")]
    pub spawn: Option<String>,
    #[arg(long = "capacity")]
    pub capacity: Option<usize>,
    #[arg(long = "create-session-in-dir")]
    pub create_session_in_dir: bool,
    #[arg(long = "no-create-session-in-dir")]
    pub no_create_session_in_dir: bool,
    /// iroh relay server: 'off' (LAN only, default), 'default' (n0 public relay — testing only), or https:// URL
    #[arg(long = "relay", env = "KRAUT_IROH_RELAY", default_value = "off")]
    pub relay: String,
}

#[derive(Debug, Subcommand, Clone)]
pub enum SignCommands {
    /// One-shot PQC setup: Suite 4 root (stored in OS Keychain) + Suite 3 signing key + statement
    Setup {
        /// Directory for key files (default: ~/.kraut-release-keys)
        #[arg(long = "keys")]
        keys: Option<PathBuf>,
        /// Key statement generation number
        #[arg(long = "generation", default_value_t = 1)]
        generation: u64,
        /// Statement validity in days
        #[arg(long = "expires-days", default_value_t = 365)]
        expires_days: u64,
        /// Overwrite existing keys in --keys
        #[arg(long = "force")]
        force: bool,
    },
    /// Sign a new Suite 3 CI signing key appointment statement using the Suite 4 root key
    Statement {
        /// Directory containing signing.pub.hex (and fallback root.key)
        #[arg(long = "keys")]
        keys: Option<PathBuf>,
        /// Monotonic generation number (must be >= previously accepted)
        #[arg(long = "generation")]
        generation: u64,
        /// Statement validity in days
        #[arg(long = "expires-days", default_value_t = 365)]
        expires_days: u64,
    },
    /// Sign a release artifact SHA-256 and release statement using the Suite 3 signing key
    Release {
        /// Directory containing signing.key, pqc-signing-key-statement.txt[.pqc.sig], root.pub.hex
        #[arg(long = "keys")]
        keys: Option<PathBuf>,
        /// Path to release archive (.tar.gz or .zip)
        #[arg(long = "artifact")]
        artifact: PathBuf,
        /// Release version without leading 'v' (e.g. 0.1.4)
        #[arg(long = "version")]
        version: String,
        /// Download URL recorded in the manifest
        #[arg(long = "url")]
        url: String,
        /// Target platform (<os>-<arch>, e.g. macos-aarch64)
        #[arg(long = "platform")]
        platform: String,
        /// App ID bound into the statement
        #[arg(long = "app", default_value = "kraut")]
        app: String,
        /// Minimum signing-key generation required by clients
        #[arg(long = "min-generation", default_value_t = 1)]
        min_generation: u64,
        /// Directory to write sibling GitHub Release sidecars into
        #[arg(long = "sidecars")]
        sidecars: Option<PathBuf>,
        /// Output path for the *.pqc-manifest.json file
        #[arg(long = "out")]
        out: Option<PathBuf>,
    },
    /// Verify a *.pqc-manifest.json and artifact against a Suite 4 root public key hex
    Verify {
        /// Path to *.pqc-manifest.json
        #[arg(long = "manifest")]
        manifest: PathBuf,
        /// Path to release archive
        #[arg(long = "artifact")]
        artifact: PathBuf,
        /// Suite 4 root public key hex (or path to root.pub.hex)
        #[arg(long = "root-pub")]
        root_pub: String,
        /// Expected app ID
        #[arg(long = "app", default_value = "kraut")]
        app: String,
        /// Expected platform (<os>-<arch>)
        #[arg(long = "platform")]
        platform: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DaemonCommands {
    /// Run the supervisor in the foreground
    Run { json_path: Option<PathBuf> },
    /// Show daemon pid, version, uptime
    Status,
    /// Tail the daemon log
    Logs,
    /// Shut down the supervisor and terminate background sessions
    Stop {
        #[arg(long = "any")]
        any: bool,
        #[arg(long = "keep-workers")]
        keep_workers: bool,
    },
    /// Remove the background service
    Uninstall,
}

#[derive(Debug, Args)]
pub struct SelfHostedRunnerArgs {
    #[command(subcommand)]
    pub command: Option<SelfHostedRunnerCommands>,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub args: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum SelfHostedRunnerCommands {
    /// Guide through making an environment and starting a first runner
    Setup {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Diagnose runner or session failures
    Doctor {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Start runners on demand via a spawn-runner script
    Orchestrator {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Print what is in a session's token
    DecodeToken {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    /// `Cli` derives 140+ flags and subcommands; in unoptimized debug builds `clap_derive`
    /// can overflow the default 1–2 MB test-thread stack (especially on Windows/macOS).
    fn with_large_stack<F, R>(f: F) -> R
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(f)
            .expect("spawn test thread")
            .join()
            .expect("test thread panicked")
    }

    #[test]
    fn clap_debug_assert_no_conflicts() {
        with_large_stack(|| Cli::command().debug_assert());
    }

    #[test]
    fn parse_skip_permissions_and_prompt() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from(["kraut", "--dangerously-skip-permissions", "fix tests"])
                .expect("parse failed");
            assert!(cli.dangerously_skip_permissions);
            assert_eq!(cli.prompt.as_deref(), Some("fix tests"));
        });
    }

    #[test]
    fn parse_print_stream_json() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from(["kraut", "-p", "hi", "--output-format", "stream-json"])
                .expect("parse failed");
            assert!(cli.print);
            assert_eq!(cli.prompt.as_deref(), Some("hi"));
            assert_eq!(cli.output_format, OutputFormat::StreamJson);
        });
    }

    #[test]
    fn parse_opencode_model_and_hidden_flags() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from([
                "kraut",
                "--model",
                "openai/gpt-5",
                "--provider",
                "openai",
                "--thinking",
                "adaptive",
                "--max-turns",
                "10",
                "--agent-id",
                "a1",
                "--sdk-url",
                "ws://127.0.0.1:9999",
            ])
            .expect("parse failed");
            assert_eq!(cli.model.as_deref(), Some("openai/gpt-5"));
            assert_eq!(cli.provider.as_deref(), Some("openai"));
            assert_eq!(cli.undocumented.thinking.as_deref(), Some("adaptive"));
            assert_eq!(cli.max_turns, 10);
            assert_eq!(cli.internal.agent_id.as_deref(), Some("a1"));
            assert_eq!(cli.internal.sdk_url.as_deref(), Some("ws://127.0.0.1:9999"));
        });
    }

    #[test]
    fn parse_optional_value_flags_with_prompt() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from(["kraut", "-r", "hello"]).expect("parse failed");
            assert_eq!(cli.resume, Some(None));
            assert_eq!(cli.prompt.as_deref(), Some("hello"));

            let cli2 = Cli::try_parse_from(["kraut", "--resume=sess-123", "continue please"])
                .expect("parse failed");
            assert_eq!(cli2.resume, Some(Some("sess-123".to_string())));
            assert_eq!(cli2.prompt.as_deref(), Some("continue please"));

            let cli3 = Cli::try_parse_from(["kraut", "-d", "do work"]).expect("parse failed");
            assert_eq!(cli3.debug, Some(None));
            assert_eq!(cli3.prompt.as_deref(), Some("do work"));
        });
    }

    #[test]
    fn parse_mcp_add_trailing_args() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from(["kraut", "mcp", "add", "foo", "npx", "-y", "bar"])
                .expect("parse failed");
            match cli.command {
                Some(Commands::Mcp {
                    command:
                        Some(McpCommands::Add {
                            name,
                            command_or_url,
                            args,
                            ..
                        }),
                }) => {
                    assert_eq!(name, "foo");
                    assert_eq!(command_or_url, "npx");
                    assert_eq!(args, vec!["-y", "bar"]);
                }
                other => panic!("unexpected command: {other:?}"),
            }
        });
    }

    #[test]
    fn parse_plugin_marketplace_list() {
        with_large_stack(|| {
            let cli = Cli::try_parse_from(["kraut", "plugin", "marketplace", "list", "--json"])
                .expect("parse failed");
            match cli.command {
                Some(Commands::Plugin {
                    command:
                        PluginCommands::Marketplace {
                            command: MarketplaceCommands::List { json },
                        },
                }) => assert!(json),
                other => panic!("unexpected command: {other:?}"),
            }
        });
    }

    #[test]
    fn parse_subcommand_aliases_and_hidden() {
        with_large_stack(|| {
            let cli_plugins =
                Cli::try_parse_from(["kraut", "plugins", "list"]).expect("parse plugins failed");
            assert!(matches!(
                cli_plugins.command,
                Some(Commands::Plugin {
                    command: PluginCommands::List { .. }
                })
            ));

            let cli_kill =
                Cli::try_parse_from(["kraut", "kill", "abc"]).expect("parse kill failed");
            assert!(matches!(cli_kill.command, Some(Commands::Stop { .. })));

            let cli_upgrade =
                Cli::try_parse_from(["kraut", "upgrade"]).expect("parse upgrade failed");
            assert!(matches!(cli_upgrade.command, Some(Commands::Update { .. })));

            let cli_rc = Cli::try_parse_from(["kraut", "rc", "-v", "-c"]).expect("parse rc failed");
            assert!(matches!(cli_rc.command, Some(Commands::RemoteControl(_))));

            let cli_daemon =
                Cli::try_parse_from(["kraut", "daemon", "status"]).expect("parse daemon failed");
            assert!(matches!(
                cli_daemon.command,
                Some(Commands::Daemon {
                    command: Some(DaemonCommands::Status),
                    ..
                })
            ));
        });
    }

    #[test]
    fn help_hides_internal_flags_and_subcommands() {
        with_large_stack(|| {
            let mut cmd = Cli::command();
            let help = cmd.render_help().to_string();
            assert!(help.contains("--dangerously-skip-permissions"));
            assert!(help.contains("--provider"));
            assert!(help.contains("--cloud"));
            assert!(!help.contains("--agent-id"));
            assert!(!help.contains("--sdk-url"));
            assert!(!help.contains("--max-thinking-tokens"));
            assert!(!help.contains("self-hosted-runner"));
        });
    }
}
