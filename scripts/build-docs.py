#!/usr/bin/env python3
"""Generate static Kraut Code documentation pages under site/docs/<slug>/index.html.

Mirrors the doc URL paths referenced by Claude Code CLI (rewritten for Kraut Code)
and reuses the existing offline guides in docs/guide/*.md so nothing is duplicated.
"""
from __future__ import annotations

import html
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent
SITE_DOCS = ROOT / "site" / "docs"
GUIDE_DIR = ROOT / "docs" / "guide"

# (slug, title, summary, markdown_or_guide_filename)
PAGES: list[tuple[str, str, str, str]] = [
    ("setup", "Setup & Install", "Install Kraut Code, verify SHA-384, and run your first session.", "guide:getting-started.md"),
    ("providers", "Providers & Keyring", "32 built-in providers, OS keyring storage, --model auto, and local models.", "guide:providers.md"),
    ("sessions-and-archive", "Sessions & Archive", "Resume, fork, export, OpenCode/Kimi scanning, base64 deduplication, and GUI hub.", "guide:sessions-and-archive.md"),
    ("costs", "Costs & Usage", "Color-coded local spend tracking, prompt caching, pricing cache, and retro analysis.", "guide:usage-and-routing.md"),
    ("sandboxing", "Sandboxing & Search", "macOS Seatbelt, Linux Bubblewrap, secret scrubbing, Brave/x402/CDP search.", "guide:search-and-sandbox.md"),
    ("updates-and-signing", "Updates & Verification", "Auto-update, rollback, SHA-384 checksums, and signed releases.", "guide:updates-and-signing.md"),
    ("remote-control", "Remote Control & QR Pairing", "Pair your phone over your local network with a QR code — no cloud account needed.", "guide:companion-android.md"),
    (
        "permissions",
        "Permissions & Folder Trust",
        "How Kraut Code asks before running tools, manages allow/deny rules, and verifies folder trust.",
        """# Permissions & Folder Trust

Kraut Code asks before executing shell commands, editing files outside safe bounds, or calling mutating tools.

## Folder Trust Dialog
When you open a folder for the first time, Kraut Code shows a trust prompt (`Yes, I trust this folder` / `No, exit`) linking here. Trust decisions are stored locally and can be reset at any time.

## Permission Modes (`Shift+Tab` or `/permissions`)
- `manual` (default): prompts before risky tool calls.
- `acceptEdits`: auto-accepts file edits inside the workspace while still confirming shell commands.
- `plan`: read-only planning mode.
- `bypassPermissions` (`--dangerously-skip-permissions`): skips confirmation prompts — use only in trusted folders or sandboxes.

## Allow / Deny Rules
Kraut Code reads Claude-compatible rules from `.claude/settings.local.json`, `.claude/settings.json`, and `~/.claude/settings.json`:
- `--allowedTools "Read,Grep,Bash(git status)"`
- `--disallowedTools "Bash(rm -rf *)"`
- `--permission-prompt-tool <mcp-tool>` for headless approval hooks.

Use `/permissions` in the TUI to inspect active rules and modes, or `/fewer-permission-prompts` to suggest scoped allow-list rules from your session history.
""",
    ),
    (
        "permission-modes",
        "Permission Modes",
        "Compare manual, acceptEdits, plan, auto, and bypassPermissions modes.",
        """# Permission Modes

Cycle modes interactively with `Shift+Tab`, open `/permissions`, or pass `--permission-mode <mode>`.

| Mode | File Edits | Shell Commands | Use Case |
| --- | --- | --- | --- |
| `manual` | Ask | Ask | Default safe interactive coding |
| `acceptEdits` | Allow in workspace | Ask | Rapid refactors |
| `plan` | Read-only | Read-only | Exploring and designing before edits |
| `bypassPermissions` | Allow | Allow | Trusted CI / sandboxed containers |

See `/docs/permissions` for allow/deny rules and `/docs/sandboxing` for OS-level containment.
""",
    ),
    (
        "settings",
        "Settings & Configuration",
        "Compatible ~/.claude/settings.json layering, --settings, and /config.",
        """# Settings & Configuration

Kraut Code reads the same layered settings files as Claude Code:
1. `~/.claude/settings.json` (user defaults)
2. `.claude/settings.json` (shared project config)
3. `.claude/settings.local.json` (local machine overrides)
4. `--settings <file-or-json>` (CLI override)

Control which layers load with `--setting-sources user,project,local`, or inspect and toggle UI preferences interactively with `/config`.

API keys are never written into settings files — Kraut Code stores them in the OS keyring (`kraut auth` or `/keys`).
""",
    ),
    (
        "cli-reference",
        "CLI Reference",
        "Flags, subcommands, aliases, and examples for kraut.",
        """# CLI Reference

Run `kraut --help` for the full flag list (68/68 documented Claude Code flags plus Kraut extras).

## Common Flags
- `-p`, `--print`: non-interactive print mode
  - `--output-format text|json|stream-json`: structured JSON/NDJSON envelopes
  - `--json-schema <schema>`: validate structured output and strip markdown fences in `result`
  - `--max-turns <n>`, `--max-budget-usd <usd>`: turn and spend safety caps
- `-c`, `--continue` / `-r`, `--resume [id]`: resume local JSONL sessions
- `--model <spec>`: Claude alias (`haiku`, `sonnet`, `opus`), `provider:model`, `auto`, or local GGUF/HF path
  - `--effort low|medium|high|xhigh`: thinking effort for the selected model
- `--bare`: skip connectors/auto-discovery overhead
- `--safely-skip-permissions`: open the sandbox permissions overlay before running
- `--dangerously-skip-permissions`: bypass permission prompts

## Key Subcommands
- `kraut gui` — open the unified static Azul CPU GUI (Sessions, Archive, Voice, QR Pairing)
- `kraut remote-control` — generate an `azrv2` pairing offer & QR code
  - `--relay <off|default|https://url>`: choose the iroh relay
- `kraut docs [topic]` — read built-in offline guides in the terminal
- `kraut usage` — local spend breakdown by provider and model
  - `--retro`: cheaper-model analysis across past sessions
- `kraut update` / `kraut sign setup` — SHA-384 verified updates & PQC release signing
  - `--check`: check for a newer release without installing
- `kraut mcp`, `kraut plugin` (`plugins`), `kraut stop` (`kill`), `kraut update` (`upgrade`)
""",
    ),
    (
        "commands",
        "Slash Commands",
        "Built-in slash commands for sessions, branching, sandboxing, search, docs, and more.",
        """# Slash Commands

Press `/` in the TUI to open the fuzzy command palette. Kraut Code includes Claude Code's slash commands plus built-in additions for sandboxing, branching, document I/O, search, archiving, and publishing.

## Session & Branching
- `/clear` — clear the current conversation view and start fresh in the same directory
- `/compact` — summarize older turns to shrink the context window and cut token cost
- `/context` — inspect token usage broken down by system prompt, tools, files, and messages
- `/autocompact` — toggle or adjust automatic compaction threshold when context fills up
- `/resume [id]` — open the session picker or jump directly to a saved session
- `/rewind` — roll back the conversation to an earlier user prompt
- `/fork` — duplicate the current session into a separate independent branch
- `/btw <question>` — ask a side question or branch quickly without losing your main thread
- `/freeze` — pause and suspend running subagents immediately so you can resume them later
- `/rename <title>` — give the current session a custom display name
- `/overview` — show session count, token spend, and archive health at a glance
- `/archive` — open the dry-run archive dialog to back up old sessions before deleting anything
  - Select a date range (oldest first) and destination before confirming
- `/recap` — generate a short summary of what happened in the current session

## Sandbox, CI & Publishing
- `/run <cmd>` — run a command inside a local overlay sandbox without touching a git worktree
- `/ci` — dispatch a build or workflow job to your configured CI runner network
  - `/ci` also lets you inspect runners, add servers, and manage jobs
- `/sandbox` (`Ctrl+P`) — open the sandbox permissions dialog
  - Control allowed filesystem paths (read vs write), visible environment variables, network access, and secret store / cache bindings
  - Opens automatically when a tool attempts to access a blocked path or network host
- `/ship` — publish built sites or release artifacts to your configured deployment target

## Documents & Files
- `/import <path>` — bring local files (including `docx`, `xlsx`, `html`, and `pdf`) into the sandbox
- `/export [path]` — write sandbox outputs or conversation transcripts out to disk
  - Supports Markdown, `docx`, `xlsx`, `html`, and native HTML-to-PDF rendering

## Search & Models
- `/search` — configure layered web search and retrieval providers
  - Choose local Chrome CDP, Brave search with x402 USDC micropayments, DuckDuckGo, or custom RAG adapters
- `/providers` — browse and configure all 32 supported providers (cloud, European ZDR, crypto-funded, and local)
- `/model [spec]` — switch the active model (alias, `provider:model`, `auto`, or local GGUF/HF path)
- `/kev` — configure the opt-in local decision model that routes prompts by complexity
- `/effort` — open the effort picker (`low`, `medium`, `high`, `xhigh`) for thinking depth
- `/fast` — toggle lower-latency mode on supported models

## Configuration & Account
- `/config` — open interactive settings for UI, model defaults, and behavior
- `/theme` — switch terminal color themes and contrast presets
- `/focus` — toggle focused view to minimize chrome while reading or writing
- `/permissions` — review and edit tool allow/deny rules and permission mode
- `/hooks` — inspect configured pre-tool, post-tool, and lifecycle shell hooks
- `/mcp` — list and inspect connected MCP servers (Claude, OMP, and Pi configs)
- `/skills` — list detected skills loaded from your project and user directories
- `/plugin` — browse, inspect, and manage installed plugins
- `/keys` — inspect keyring entries, spot plaintext keys on disk, and prune stale tokens
- `/usage` — view spend and token breakdown by provider and model
- `/doctor` — diagnose environment, keyring, sandbox, and binary setup issues
- `/upgrade` — check for and install a newer signed Kraut Code release
- `/help` — open the help overlay with keybindings, commands, and the built-in **Docs** tab
- `/about` — show version, license, and build details

## Desktop, Voice & Mobile
- `/desktop` — launch the native static Azul CPU GUI (`kraut gui`)
- `/voice` — toggle push-to-talk dictation in GUI mode
- `/remote-control` — generate a local `azrv2` pairing offer and QR code for companion devices

## Workflows
- `/init` — scan the repository and generate a starter `CLAUDE.md`
- `/code-review` — run a structured review over your current diff or branch
- `/security-review` — scan changes for common security and permission issues
- `/simplify` — propose smaller, clearer refactors without changing behavior
- `/verify` — run project checks and verify the current change works end-to-end
- `/batch` — fan out repetitive edits across many files
- `/deep-research` — run a multi-step investigation across the repo and configured search providers
""",
    ),
    (
        "hooks",
        "Hooks",
        "Automate shell checks around tool calls and session lifecycle events.",
        """# Hooks

Hooks let you run your own shell commands automatically before or after tools execute, or when a session starts or is set up. This is useful for formatting, linting, logging, or blocking risky edits with your own policy script.

## Where Hooks Are Configured
Kraut Code reads hooks from either:
- `.claude/settings.json` (project-level)
- `~/.claude/settings.json` (user-level)

## Supported Lifecycle Events
- **Pre-tool hooks**: run before a tool call executes (can inspect or block the action)
- **Post-tool hooks**: run after a tool call finishes (for formatting, checks, or notifications)
- **Setup & session-start hooks**: run when initializing a session

## Inspecting Hooks
Run `/hooks` inside the TUI to see which hooks are currently loaded and active for your workspace.
""",
    ),
    (
        "mcp",
        "MCP Servers",
        "Connect Model Context Protocol servers across Claude, OMP, and Pi configs.",
        """# MCP Servers

Kraut Code supports Model Context Protocol (MCP) servers so your agent can use external tools, databases, and APIs through one standard interface.

## Config Sources
MCP server definitions are discovered automatically from:
- `.mcp.json` in your project root
- `.claude/settings.json` and `~/.claude/settings.json`
- `~/.omp/agent/mcp.json` (OMP/Pi configs)
- `--mcp-config <file-or-json>` passed on the command line

Pass `--strict-mcp-config` if you want to ignore ambient config files and load only what you explicitly provide.

## Managing Servers
```sh
kraut mcp list
kraut mcp add my-server -- npx -y @modelcontextprotocol/server-filesystem .
```

Inside the TUI, run `/mcp` to inspect connected servers and available tools.
""",
    ),
    (
        "memory",
        "Memory & Context Files",
        "CLAUDE.md, AGENTS.md, and workspace instruction discovery.",
        """# Memory & Context Files

Kraut Code automatically reads project and user instruction files so you do not have to repeat conventions, build commands, or coding style in every prompt.

## Discovered Files
- `CLAUDE.md` in your repository root and nested directories
- `AGENTS.md` if your repo uses agent instructions
- User-level instructions under `~/.claude/`

## Commands
- `/memory` — inspect which context files are currently loaded into the session
- `/init` — scan the repository and generate a concise starter `CLAUDE.md`
""",
    ),
    (
        "model-config",
        "Model Configuration",
        "Model aliases, provider prefixes, effort levels, and prompt caching.",
        """# Model Configuration

Pick a model when launching Kraut Code with `--model`, or switch mid-session with `/model`.

## Selecting a Model
- **Short aliases**: `haiku`, `sonnet`, `opus`
- **Provider-prefixed models**: `anthropic:...`, `openrouter:...`, `hetzner:...`, `groq:...`, `venice:...`, `zai:...`, `ollama:...`, `hf:...`
  - Example: `kraut --safely-skip-permissions --model hetzner:glm-5.3`
- **Local models**: pass a local GGUF or Hugging Face model path directly

## Thinking Effort
Adjust reasoning depth with `--effort` on the CLI or `/effort` in the TUI:
- `low` — fastest, lowest token usage
- `medium` — balanced default
- `high` — deeper planning and code analysis
- `xhigh` — maximum reasoning depth on supported models

## Prompt Caching
Use `--cache-ttl 1h` when working on long sessions with providers that support extended prompt caching.

## Optional Auto-Routing
You can opt into automatic routing with `--model auto` (or a pool like `--model ant:auto:opus-4-6,sonnet-4-6`). Configure the optional local Kev-0.6B router anytime with `/kev`.

See `/docs/providers` for the full list of 32 supported providers.
""",
    ),
    (
        "plugins",
        "Plugins & Skills",
        "Load Claude, OMP, and Pi plugins, SKILL.md files, and custom commands.",
        """# Plugins & Skills

Extend Kraut Code with reusable workflows, MCP tools, and `SKILL.md` instruction packs from Claude Code, OMP, or Pi ecosystems.

## Where Plugins & Skills Are Loaded From
- `.claude/plugins/` in your repository
- `--plugin-dir <path>` or `--plugin-url <url>` passed at startup
- External `SKILL.md` directories from OMP and Pi setups (auto-detected)

## Managing Plugins
```sh
kraut plugin list
kraut plugins marketplace list
```

Inside a running session:
- `/plugin` — browse and manage installed plugins
- `/skills` — list loaded skills
- `/reload-plugins` / `/reload-skills` — pick up changes without restarting
""",
    ),
    (
        "env-vars",
        "Environment Variables",
        "Environment variables controlling auth, relays, search, updates, and debugging.",
        """# Environment Variables

Prefer storing API keys in your OS keyring with `kraut auth` or `/keys` rather than exporting them in shell profiles. Environment variables are useful for CI, relays, and overrides.

| Variable | Purpose |
| --- | --- |
| `ANTHROPIC_API_KEY` | Anthropic API key (prefer OS keyring via `kraut auth`) |
| `BRAVE_API_KEY` | Brave Search API key for WebSearch |
| `KRAUT_IROH_RELAY` | `off` (LAN only, default), `default` (testing relay), or custom `https://` URL |
| `KRAUT_CDP_URL` | Local Chrome DevTools endpoint (default `http://127.0.0.1:9222`) |
| `DISABLE_AUTOUPDATER=1` / `KRAUT_NO_AUTO_UPDATE=1` | Disable background release checks |
| `KRAUT_NO_GUI=1` | Fetch the CLI-only binary when running `install.sh` |
""",
    ),
    (
        "keybindings",
        "Keybindings",
        "Keyboard shortcuts for transcript scrolling, editing, dialogs, and mode switching.",
        """# Keybindings

## Session & Mode Controls
- `Shift+Tab` — cycle permission mode (`manual` → `acceptEdits` → `plan` → `bypassPermissions`)
- `Ctrl+P` — open the `/sandbox` permissions dialog
- `Ctrl+O` — toggle expanded tool output / view
- `Ctrl+T` — toggle thinking / task display
- `Ctrl+L` — redraw and clear screen chrome
- `Ctrl+C` — clear input or interrupt active work (double press to exit)
- `Ctrl+D` — exit when the input box is empty
- `Esc` — close the active modal or cancel a live preview
- `/` — open the slash-command palette (when typing at the start of the prompt)
- `Down` — open the background jobs / subagents manager when the prompt is empty and tasks are running

## Prompt Editing & Navigation
- `Enter` — submit prompt
- `Shift+Enter` / `Alt+Enter` / `Ctrl+J` — insert a newline
- `Ctrl+V` — paste text or an image from the clipboard
- `Left` / `Right` — move cursor (`Shift` extends selection)
- `Home` / `Ctrl+A` — jump to start of line (`Shift+Home` selects to start)
- `End` / `Ctrl+E` — jump to end of line (`Shift+End` selects to end)
- `Ctrl+W` / `Backspace` — delete word backward / delete character or selection
- `Ctrl+U` — delete to start of line
- `Ctrl+K` — delete to end of line
- `Delete` — delete character forward or selection
- `Up` / `Down` — navigate prompt history

## Transcript & Dialogs
- `PageUp` / `PageDown` — scroll transcript
- `Ctrl+Home` / `Ctrl+End` — jump to top / bottom (`End` also jumps to bottom when input is empty)
- `Up` / `Down` or `j` / `k` — move selection in dialogs and menus
- `1` / `2` — quick-select options in confirmation prompts
- `Enter` — confirm selection
- `Esc` / `q` — close dialog

Open `/help` → **Keybindings** in the TUI for an in-app summary.
""",
    ),
    (
        "interactive-mode",
        "Interactive TUI Mode",
        "Prompt box, transcript navigation, mouse controls, and drag-and-drop.",
        """# Interactive TUI Mode

Running `kraut` with no prompt opens the full interactive terminal interface built with `ratatui`.

## Layout & Navigation
- The input box stays pinned at the bottom so you can compose your next message while output streams.
- Scroll the transcript with `PageUp`/`PageDown`, `Ctrl+Home`/`Ctrl+End`, or your mouse wheel.
- Clickable dialogs, effort pickers, and expandable tool entries respond to mouse clicks and hover highlights.
- Dragging files into the terminal automatically unescapes and attaches their paths.

## Display Controls
- Toggle compact density with `/focus` or customize colors with `/theme`.
- Adjust UI defaults anytime with `/config`.
""",
    ),
    (
        "output-styles",
        "Output Styles",
        "Switch between default, concise, explanatory, and learning response styles.",
        """# Output Styles

Control how verbose and structured the assistant's responses are. Run `/output-style` to cycle, or pass an explicit style name:

- `/output-style default` — balanced explanations and code changes
- `/output-style concise` — short, direct answers with minimal commentary
- `/output-style explanatory` — extra context explaining why changes were made
- `/output-style learning` — step-by-step walkthrough style for exploring unfamiliar codebases
""",
    ),
    (
        "security",
        "Security & Safety",
        "How Kraut Code keeps your keys, files, and shell commands safe.",
        """# Security & Safety

Kraut Code is built to keep your machine and credentials protected by default:

- Written in safe Rust with strict compiler checks against memory errors and accidental crashes.
- API keys live in your OS keyring (Keychain / Credential Manager / Secret Service) — never printed or saved to logs.
- Shell commands can be isolated with macOS Seatbelt or Linux Bubblewrap, with API keys and tokens scrubbed from child shells (see `/docs/sandboxing`).
- Downloads are verified with SHA-384 checksums and optional post-quantum signatures before replacing your binary (see `/docs/updates-and-signing`).
""",
    ),
    (
        "data-usage",
        "Data Usage & Privacy",
        "Local-first by default: no telemetry, local session logs, and archives you control.",
        """# Data Usage & Privacy

Kraut Code is local-first and sends no telemetry or fingerprinting back to us.

## What Stays on Your Machine
- **Session transcripts**: stored locally as JSONL files so you can search, resume, or archive them anytime.
- **Usage ledger**: local token and spend tracking at `~/.kraut/usage.jsonl`.
- **API keys**: stored in your OS keyring, never written into logs or prompt files.
- **Pairing offers**: written locally under `~/.kraut/companion-offer.txt` when you run remote control.

Prompts are sent only to the model provider you explicitly choose. Review your options anytime with `/privacy-settings`.
""",
    ),
    (
        "errors",
        "API Errors & Recovery",
        "Interactive API error modal, automatic key detection, and rate-limit guidance.",
        """# API Errors & Recovery

When a model provider returns an authentication (`401`/`403`), billing, or rate-limit (`429`) error, Kraut Code opens a recovery dialog instead of silently failing.

## What You Can Do From the Dialog
- **Paste a new API key**: Kraut auto-detects the provider from common prefixes (such as `sk-ant-...`, `sk-or-...`, or `AIza...`) and saves it straight to your OS keyring.
- **Switch model or provider**: jump directly to another configured provider or local model.
- **Inspect usage and limits**: view session cost, tokens, and quota status.
- **Manage keys (`/keys`)**: spot stale, duplicate, or plaintext keys on disk and clean them up.
""",
    ),
    (
        "changelog",
        "Changelog & Releases",
        "Release history, SHA-384 sidecars, and upgrade instructions.",
        """# Changelog & Releases

Download binaries, checksums, and release notes at [krautcode.app/releases.html](/releases.html) or on [GitHub Releases](https://github.com/fschutt/kraut-code/releases).

## Checking for Updates
```sh
kraut update --check
kraut update
```

Inside the TUI, run `/upgrade` to check for and install a newer signed release.
""",
    ),
    (
        "amazon-bedrock",
        "Amazon Bedrock",
        "Using Bedrock models via an OpenAI-compatible gateway/proxy in Kraut Code.",
        """# Amazon Bedrock

Kraut Code recognizes the `bedrock:` (`amazon-bedrock`, `aws-bedrock`) provider prefix and `AWS_BEARER_TOKEN_BEDROCK` / `AWS_ACCESS_KEY_ID` metadata.

## Current Support
Kraut Code ships a **native Amazon Bedrock Runtime Converse provider** (`crates/kraut-core/src/providers/bedrock.rs`) supporting:
1. **Bearer token**: `AWS_BEARER_TOKEN_BEDROCK`
2. **Native AWS SigV4** (directly reusing `azlin-storage::sigv4::sign`, zero duplicated crypto): `AWS_ACCESS_KEY_ID` + `AWS_SECRET_ACCESS_KEY` (+ optional `AWS_SESSION_TOKEN`, region via `AWS_REGION` / `AWS_DEFAULT_REGION`, default `us-east-1`).
3. **Custom OpenAI-compatible proxy**: set `baseUrl` in `~/.kraut/providers.json` if routing through LiteLLM or an internal gateway.

```json
{
  "bedrock": {
    "baseUrl": "https://your-bedrock-proxy.example/v1",
    "apiKeyEnv": "AWS_BEARER_TOKEN_BEDROCK"
  }
}
```

Use `/setup-bedrock` in the TUI to inspect configuration hints.
""",
    ),
    (
        "google-vertex-ai",
        "Google Vertex AI",
        "Using Vertex AI models via an OpenAI-compatible gateway/proxy in Kraut Code.",
        """# Google Vertex AI

Kraut Code recognizes the `vertex:` (`google-vertex`) provider prefix and `VERTEX_API_KEY` / `GOOGLE_CLOUD_PROJECT` metadata.

## Current Support
Today, `vertex:` routes through `OpenAiCompatProvider` when a custom `base_url` is set in `~/.kraut/providers.json` (native Google OAuth / ADC signing is not yet compiled in).

Use `/setup-vertex` in the TUI to inspect configuration hints.
""",
    ),
    (
        "microsoft-foundry",
        "Azure OpenAI / Foundry",
        "Configure Azure OpenAI and Microsoft Foundry deployments in Kraut Code.",
        """# Azure OpenAI / Foundry

Kraut Code supports `azure:` (`azure-openai`, `foundry`) directly through `OpenAiCompatProvider`.

Set your deployment `baseUrl` in `~/.kraut/providers.json` and store your key in the OS keyring (or `AZURE_OPENAI_API_KEY` / `AZURE_API_KEY`):

```json
{
  "azure": {
    "baseUrl": "https://your-resource.openai.azure.com/openai/deployments/your-deployment"
  }
}
```
""",
    ),
    (
        "self-hosted-environments",
        "Self-Hosted & Azlin",
        "Run Kraut Code with local models, self-hosted relays, /ship deploys, and private backups.",
        """# Self-Hosted & Azlin

Kraut Code works nicely with self-hosted infrastructure and Azlin services:

- **Publish sites & artifacts (`kraut ship`)**: deploys a folder via `azproxy deploy` with secret scanning and signed bundles.
- **Encrypted archive backups (`kraut archive --azlin`)**: uploads session `.zip` archives to S3-compatible Azlin Drives (`AZLIN_S3_ENDPOINT`, `AZLIN_S3_BUCKET`).
- **Local or self-hosted mobile relay**: set `KRAUT_IROH_RELAY=off` (default LAN-only), `default`, `azlin`, or your own `https://` relay URL.
- **Document I/O (`docx`, `xlsx`, `html`, `pdf`)**: read Office files directly in sessions, convert HTML to PDF natively, and move files with `/import <path>` and `/export`.

```sh
kraut ship ./dist --site app.example.org --network prod
kraut ship ./dist --site app.example.org --network prod --percent 0 --acme --dry-run
kraut archive --azlin --azlin-bucket my-drive-bucket
```

If you are hosting your own models, point Kraut at Ollama (`ollama:...`), Hetzner (`hetzner:...`), or any OpenAI-compatible URL in `~/.kraut/providers.json`.
""",
    ),
]


def read_workspace_version() -> str:
    """Read the current workspace version from Cargo.toml (mirrors azul-doc latest_api_version)."""
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', cargo, flags=re.M)
    return m.group(1) if m else "0.0.0"


# Grouped left-sidebar navigation (mirrors azul-doc site_map / docs_pages).
NAV_GROUPS: list[tuple[str, list[str]]] = [
    ("Start", ["setup", "interactive-mode", "cli-reference", "commands", "keybindings"]),
    ("Daily Coding", ["model-config", "output-styles", "memory", "hooks", "mcp", "plugins"]),
    ("Models & Spend", ["providers", "costs", "errors", "amazon-bedrock", "google-vertex-ai", "microsoft-foundry"]),
    ("Security & Storage", ["permissions", "permission-modes", "sandboxing", "security", "data-usage", "sessions-and-archive"]),
    ("Desktop & Self-Hosted", ["remote-control", "self-hosted-environments", "updates-and-signing", "settings", "env-vars", "changelog"]),
]

# Screenshot catalog (slug -> (filename, caption, alt)).
# Every doc page displays a relevant framed screenshot (<figure class="pd-figure">).
SHOTS: dict[str, tuple[str, str, str]] = {
    "archive": (
        "/screenshots/native-kraut-archive.png",
        "Real macOS Terminal running `kraut archive --list` across Claude, OpenCode, Antigravity, Gemini, and Kimi sessions.",
        "Real macOS Terminal running kraut archive --list showing session sizes oldest-first",
    ),
    "providers": (
        "/screenshots/native-kraut-providers.png",
        "Real macOS Terminal running `kraut providers` listing all 32 built-in providers and auth status.",
        "Real macOS Terminal running kraut providers listing 32 providers",
    ),
    "private": (
        "/screenshots/native-kraut-private.png",
        "Real macOS Terminal running `kraut providers --category private` showing EU, ZDR, TEE, and crypto-funded hosts.",
        "Real macOS Terminal running kraut providers --category private",
    ),
    "usage": (
        "/screenshots/native-kraut-usage.png",
        "Real macOS Terminal running `kraut usage` with per-provider color coding and monthly spend totals.",
        "Real macOS Terminal running kraut usage showing spend by provider and model",
    ),
    "usage-retro": (
        "/screenshots/native-kraut-usage-retro.png",
        "Real macOS Terminal running `kraut usage --retro` showing deterministic cheaper-model recommendations.",
        "Real macOS Terminal running kraut usage --retro",
    ),
    "help": (
        "/screenshots/native-kraut-help.png",
        "Real macOS Terminal running `kraut --help` showing Claude Code CLI parity flags and Kraut subcommands.",
        "Real macOS Terminal running kraut --help",
    ),
    "docs": (
        "/screenshots/native-kraut-docs.png",
        "Real macOS Terminal running `kraut docs` — offline Markdown documentation built straight into the binary.",
        "Real macOS Terminal running kraut docs",
    ),
    "sandbox": (
        "/screenshots/native-kraut-sandbox.png",
        "Real macOS Terminal running `kraut doctor` verifying Seatbelt/Bubblewrap containment and secret scrubbing.",
        "Real macOS Terminal running kraut doctor sandbox status",
    ),
    "archive-modal": (
        "/screenshots/archive-modal.svg",
        "Interactive `/archive` modal with oldest-first sorting, date range filter, and size totals.",
        "Kraut Code /archive interactive modal",
    ),
    "btw": (
        "/screenshots/btw-overlay.svg",
        "Side-question `/btw` overlay streamed in Markdown without polluting your main transcript.",
        "Kraut Code /btw side-question overlay",
    ),
    "kev": (
        "/screenshots/kev-optin.svg",
        "Opt-in Kev-0.6B routing prompt shown once when running `kraut --model auto`.",
        "Kraut Code Kev-0.6B opt-in modal",
    ),
    "sandbox-keys": (
        "/screenshots/sandbox-keys.svg",
        "Smart API key vault and sandbox diagnostics inside the TUI.",
        "Kraut Code /keys and /sandbox modal",
    ),
    "search-payments": (
        "/screenshots/search-payments.svg",
        "Interactive `/search` & agentic payments modal (Brave API, x402 USDC, Chrome CDP, DuckDuckGo).",
        "Kraut Code /search and agentic payments modal",
    ),
    "haiku-review": (
        "/screenshots/native-kraut-tui.png",
        "Real macOS Terminal running the mascot-free Kraut Code TUI with rendered Markdown and proper ANSI256 contrast.",
        "Real macOS Terminal running Kraut Code TUI",
    ),
    "haiku-review-svg": (
        "/screenshots/haiku-code-review.svg",
        "Deterministic UI-script render of a Haiku 4.5 code review showing rendered Markdown, hanging bullets, and compact status bar.",
        "Kraut Code deterministic Haiku code review render",
    ),
    "gui-chat": (
        "/screenshots/native-kraut-gui-chat.png",
        "Unified `kraut gui` (static Azul CPU GUI, flora theme, Calmet UI) with dual sidebar and default Chat view.",
        "Kraut Code static Azul GUI Chat view",
    ),
}

# Default screenshot shown at the top of each doc page (unless embedded via <!-- insert:screenshot:... -->).
PAGE_DEFAULT_SHOT: dict[str, str] = {
    "setup": "help",
    "providers": "providers",
    "sessions-and-archive": "archive",
    "costs": "usage",
    "sandboxing": "sandbox",
    "updates-and-signing": "docs",
    "remote-control": "gui-chat",
    "permissions": "sandbox-keys",
    "permission-modes": "sandbox",
    "settings": "help",
    "cli-reference": "help",
    "commands": "docs",
    "hooks": "sandbox",
    "mcp": "providers",
    "memory": "docs",
    "model-config": "kev",
    "plugins": "providers",
    "env-vars": "private",
    "keybindings": "btw",
    "interactive-mode": "haiku-review",
    "output-styles": "haiku-review-svg",
    "security": "sandbox",
    "data-usage": "private",
    "errors": "sandbox-keys",
    "changelog": "help",
    "amazon-bedrock": "providers",
    "google-vertex-ai": "providers",
    "microsoft-foundry": "providers",
    "self-hosted-environments": "private",
}

# Scroll-spy script mirrored from azul-doc/src/docgen/product_docs.rs (`SPY`).
SPY_JS = (
    "(function(){var links=document.querySelectorAll('.pd-toc a');"
    "if(!links.length||!('IntersectionObserver' in window))return;"
    "var by={};links.forEach(function(a){by[a.getAttribute('href').slice(1)]=a;});var cur=null;"
    "var io=new IntersectionObserver(function(es){es.forEach(function(e){if(!e.isIntersecting)return;"
    "if(cur)cur.removeAttribute('aria-current');cur=by[e.target.id]||null;"
    "if(cur)cur.setAttribute('aria-current','true');});},{rootMargin:'-10% 0px -80% 0px'});"
    "document.querySelectorAll('.pd-content h2[id]').forEach(function(h){io.observe(h);});})();"
)

COPY_JS = (
    "(function(){document.querySelectorAll('.code-copy').forEach(function(btn){"
    "btn.addEventListener('click',function(){var code=btn.parentElement.querySelector('code');"
    "if(!code)return;navigator.clipboard.writeText(code.textContent).then(function(){"
    "btn.textContent='Copied';setTimeout(function(){btn.textContent='Copy';},1400);});});});})();"
)


def heading_slug(title: str) -> str:
    """Slugify heading text the same way as azul-doc product_docs::slug."""
    plain = re.sub(r"`([^`]+)`", r"\1", title)
    plain = re.sub(r"\*\*([^*]+)\*\*", r"\1", plain)
    out: list[str] = []
    gap = False
    for ch in plain:
        if ch.isascii() and ch.isalnum():
            if gap and out:
                out.append("-")
            gap = False
            out.append(ch.lower())
        else:
            gap = True
    return "".join(out) or "section"


def render_figure(shot_key: str, *, allow_fallback: bool = True) -> str:
    """Render a framed <figure class="pd-figure"> for a screenshot key."""
    if shot_key not in SHOTS:
        raise ValueError(f"Unknown screenshot insert key: {shot_key!r}")
    src, caption, alt = SHOTS[shot_key]
    if allow_fallback and not (ROOT / "site" / src.lstrip("/")).is_file():
        # Fallback to native-kraut-archive.png only before the new v0.1.6 captures are run.
        fallback_src, fallback_cap, fallback_alt = SHOTS["archive"]
        return (
            f'<figure class="pd-figure" data-pending-shot="{html.escape(src)}">'
            f'<img class="shot-frame" src="{fallback_src}" alt="{html.escape(fallback_alt)}" loading="lazy" />'
            f"<figcaption>{html.escape(fallback_cap)}</figcaption></figure>"
        )
    cap_html = html.escape(caption)
    cap_html = re.sub(r"`([^`]+)`", r"<code>\1</code>", cap_html)
    return (
        f'<figure class="pd-figure">'
        f'<img class="shot-frame" src="{src}" alt="{html.escape(alt)}" loading="lazy" />'
        f"<figcaption>{cap_html}</figcaption></figure>"
    )


def render_markdown(md: str, *, version: str) -> tuple[str, list[tuple[str, str]], bool]:
    """Safe Markdown -> HTML converter mirroring azul-doc product_docs.rs.

    Returns (html, toc_headings[(id, title)], saw_explicit_shot).
    """
    md = md.replace("$$VERSION$$", version).replace("$VERSION", version)
    lines = md.strip().splitlines()
    out: list[str] = []
    toc: list[tuple[str, str]] = []
    seen_ids: set[str] = set()
    saw_shot = False
    in_code = False
    code_buf: list[str] = []
    list_stack: list[tuple[int, str, bool]] = []  # (indent, tag, li_open)
    in_table = False

    def close_blocks() -> None:
        nonlocal in_table
        while list_stack:
            _, tag, li_open = list_stack.pop()
            if li_open:
                out.append("</li>")
            out.append(f"</{tag}>")
        if in_table:
            out.append("</tbody></table></div>")
            in_table = False

    def push_list_item(indent: int, tag: str, content: str) -> None:
        if in_table:
            close_blocks()
        if not list_stack:
            out.append(f"<{tag}>")
            out.append(f"<li>{inline(content)}")
            list_stack.append((indent, tag, True))
        elif indent > list_stack[-1][0]:
            out.append(f"<{tag}>")
            out.append(f"<li>{inline(content)}")
            list_stack.append((indent, tag, True))
        else:
            while list_stack and indent < list_stack[-1][0]:
                _, ptag, li_open = list_stack.pop()
                if li_open:
                    out.append("</li>")
                out.append(f"</{ptag}>")
            if list_stack and list_stack[-1][1] == tag:
                if list_stack[-1][2]:
                    out.append("</li>")
                out.append(f"<li>{inline(content)}")
                list_stack[-1] = (list_stack[-1][0], tag, True)
            else:
                if list_stack:
                    _, ptag, li_open = list_stack.pop()
                    if li_open:
                        out.append("</li>")
                    out.append(f"</{ptag}>")
                out.append(f"<{tag}>")
                out.append(f"<li>{inline(content)}")
                list_stack.append((indent, tag, True))

    def inline(text: str) -> str:
        esc = html.escape(text)
        esc = re.sub(r"`([^`]+)`", r"<code>\1</code>", esc)
        esc = re.sub(r"\*\*([^*]+)\*\*", r"<strong>\1</strong>", esc)
        esc = re.sub(
            r"\[([^\]]+)\]\((https?://[^)]+|/[^)]+)\)",
            r'<a href="\2">\1</a>',
            esc,
        )
        return esc

    def unique_id(title: str) -> str:
        base = heading_slug(title)
        cand = base
        n = 2
        while cand in seen_ids:
            cand = f"{base}-{n}"
            n += 1
        seen_ids.add(cand)
        return cand

    for raw in lines:
        s = raw.strip()
        if s.startswith("```"):
            close_blocks()
            if in_code:
                code_html = html.escape(chr(10).join(code_buf))
                out.append(
                    '<div class="docs-pre">'
                    f'<pre class="snippet"><code>{code_html}</code></pre>'
                    '<button class="code-copy" type="button">Copy</button>'
                    "</div>"
                )
                code_buf.clear()
                in_code = False
            else:
                in_code = True
            continue
        if in_code:
            code_buf.append(raw)
            continue
        if not s:
            close_blocks()
            continue
        marker = re.match(r"^<!--\s*insert:screenshot:([a-z0-9-]+)\s*-->$", s)
        if marker:
            close_blocks()
            saw_shot = True
            out.append(render_figure(marker.group(1)))
            continue
        if s.startswith("|") and s.endswith("|"):
            cells = [c.strip() for c in s.strip("|").split("|")]
            if all(set(c) <= {"-", ":", " "} for c in cells):
                continue
            if not in_table:
                close_blocks()
                out.append('<div class="doc-table-wrap"><table class="doc-table"><thead><tr>')
                out.extend(f"<th>{inline(c)}</th>" for c in cells)
                out.append("</tr></thead><tbody>")
                in_table = True
            else:
                out.append("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in cells) + "</tr>")
            continue
        if s.startswith("# "):
            # Title is rendered in the banded docs-hero (mirrors azul-doc docs_chrome.rs).
            close_blocks()
            continue
        if s.startswith("## "):
            close_blocks()
            heading_txt = s[3:].strip()
            hid = unique_id(heading_txt)
            toc.append((hid, re.sub(r"[`*]", "", heading_txt)))
            out.append(f'<h2 id="{hid}">{inline(heading_txt)}</h2>')
        elif s.startswith("### "):
            close_blocks()
            heading_txt = s[4:].strip()
            hid = unique_id(heading_txt)
            out.append(f'<h3 id="{hid}">{inline(heading_txt)}</h3>')
        elif s.startswith("- ") or s.startswith("* "):
            indent = len(raw) - len(raw.lstrip(" "))
            push_list_item(indent, "ul", s[2:])
        elif re.match(r"^\d+\.\s+", s):
            indent = len(raw) - len(raw.lstrip(" "))
            push_list_item(indent, "ol", re.sub(r"^\d+\.\s+", "", s))
        else:
            close_blocks()
            out.append(f"<p>{inline(s)}</p>")
    close_blocks()
    if in_code and code_buf:
        code_html = html.escape(chr(10).join(code_buf))
        out.append(
            '<div class="docs-pre">'
            f'<pre class="snippet"><code>{code_html}</code></pre>'
            '<button class="code-copy" type="button">Copy</button>'
            "</div>"
        )
    return "\n".join(out), toc, saw_shot


def page_shell(
    *,
    slug: str | None,
    group_name: str,
    title: str,
    description: str,
    body_html: str,
    toc: list[tuple[str, str]],
    pager_html: str,
    version: str,
) -> str:
    toc_html = ""
    if toc:
        items = "\n".join(
            f'          <li><a href="#{hid}">{html.escape(label)}</a></li>'
            for hid, label in toc
        )
        toc_html = (
            '      <aside class="pd-toc" aria-label="On this page">\n'
            '        <p class="pd-toc-title">On this page</p>\n'
            "        <ol>\n"
            f"{items}\n"
            "        </ol>\n"
            "      </aside>"
        )
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{html.escape(title)} — Kraut Code Docs</title>
  <meta name="description" content="{html.escape(description)}" />
  <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
  <link rel="stylesheet" href="/styles.css" />
</head>
<body>
  <header class="navbar" role="banner">
    <div class="container">
      <a class="fl-orb fl-orb-home" href="/" aria-label="Home">
        <span class="fl-orb-well" aria-hidden="true"></span>
        <span class="fl-orb-well-shadow" aria-hidden="true"></span>
        <span class="fl-orb-well-bounce" aria-hidden="true"></span>
        <span class="fl-orb-collar" aria-hidden="true"></span>
        <span class="fl-orb-stone" aria-hidden="true">
          <svg class="nav-brand-logo" viewBox="0 0 26.458 26.458" role="img" aria-label="Kraut Code" focusable="false">
            <defs>
              <radialGradient id="orb-orange" cx="7.0852" cy="6.1995" r="10.268" gradientTransform="matrix(1.9882 1.4077 -1.6338 2.3076 3.6338 -19.845)" gradientUnits="userSpaceOnUse">
                <stop offset="0" stop-color="#f7a64d"/>
                <stop offset="0.38" stop-color="#eb7226"/>
                <stop offset="0.76" stop-color="#a63c0c"/>
                <stop offset="1" stop-color="#6e2606"/>
              </radialGradient>
              <linearGradient id="orb-b" x1="3.8576" y1="7.9598" x2="21.816" y2="18.835" gradientTransform="matrix(1.2604 0 0 1.2604 -3.4443 -3.4443)" gradientUnits="userSpaceOnUse">
                <stop offset="0" stop-color="#bf953f"/>
                <stop offset="0.26" stop-color="#fcf6ba"/>
                <stop offset="0.50" stop-color="#b38728"/>
                <stop offset="0.75" stop-color="#fbf5b7"/>
                <stop offset="1" stop-color="#aa771c"/>
              </linearGradient>
              <g id="orb-wheel">
                <circle cx="13.229" cy="13.229" r="13" fill="#c24914"/>
                <path d="M13.23 13.23L13.23 0.23A13 13 0 0 1 24.49 6.73z" fill="#dcc17c"/>
                <path d="M13.23 13.23L24.49 6.73A13 13 0 0 1 24.49 19.73z" fill="#7c2d37"/>
                <path d="M13.23 13.23L24.49 19.73A13 13 0 0 1 13.23 26.23z" fill="#e08b3e"/>
                <path d="M13.23 13.23L13.23 26.23A13 13 0 0 1 1.97 19.73z" fill="#573d7b"/>
                <path d="M13.23 13.23L1.97 19.73A13 13 0 0 1 1.97 6.73z" fill="#396a4e"/>
              </g>
              <filter id="orb-soft" filterUnits="userSpaceOnUse" x="-4" y="-4" width="34.46" height="34.46">
                <feGaussianBlur stdDeviation="1.15"/>
              </filter>
              <mask id="orb-swirl" maskUnits="userSpaceOnUse" x="0" y="0" width="26.458" height="26.458">
                <g class="fl-orb-swirl">
                  <g filter="url(#orb-soft)">
                    <circle cx="13.229" cy="13.229" r="11.3" fill="#fff"/>
                    <g stroke="#000" stroke-linecap="round" fill="none">
                      <path d="M13.23 1.03 Q22.5 2.5 22.8 11.2 Q20.5 16.5 16.0 16.8" stroke-width="3.6"/>
                      <path d="M23.79 19.33 Q17.9 26.6 10.2 22.6 Q6.8 18.0 9.0 14.0" stroke-width="3.6"/>
                      <path d="M2.67 19.33 Q-0.7 10.6 6.7 6.0 Q12.3 5.2 14.6 9.0" stroke-width="3.6"/>
                      <path d="M23.79 7.13 Q24.6 14.8 19.4 18.2" stroke-width="2.3"/>
                      <path d="M13.23 25.43 Q6.1 22.3 5.8 16.0" stroke-width="2.3"/>
                      <path d="M2.67 7.13 Q8.8 1.9 14.8 4.4" stroke-width="2.3"/>
                    </g>
                  </g>
                </g>
              </mask>
            </defs>
            <use href="#orb-wheel"/>
            <use href="#orb-wheel" opacity="0.45" transform="rotate(18 13.229 13.229)"/>
            <use href="#orb-wheel" opacity="0.32" transform="rotate(36 13.229 13.229)"/>
            <circle cx="13.229" cy="13.229" r="12.434" fill="url(#orb-orange)" mask="url(#orb-swirl)"/>
            <circle cx="13.229" cy="13.229" r="12.73" fill="none" stroke="url(#orb-b)" stroke-width="0.6"/>
            <path d="M9.8 8.8 L14.8 13.23 L9.8 17.66" fill="none" stroke="#1f0a00" stroke-opacity="0.38" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" transform="translate(0 0.65)"/>
            <path d="M9.8 8.8 L14.8 13.23 L9.8 17.66" fill="none" stroke="#fff7ec" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>
            <path d="M15.2 17.66 H18.2" fill="none" stroke="#fff7ec" stroke-width="2.1" stroke-linecap="round"/>
          </svg>
        </span>
        <span class="fl-orb-gloss" aria-hidden="true"></span>
        <span class="fl-orb-edge" aria-hidden="true"></span>
      </a>
      <button class="fl-orb fl-orb-menu" type="button" aria-label="Open navigation menu" aria-expanded="false" aria-controls="site-nav-panel">
        <span class="fl-orb-well" aria-hidden="true"></span>
        <span class="fl-orb-well-shadow" aria-hidden="true"></span>
        <span class="fl-orb-well-bounce" aria-hidden="true"></span>
        <span class="fl-orb-collar" aria-hidden="true"></span>
        <span class="fl-orb-stone" aria-hidden="true">
          <svg class="nav-brand-logo" viewBox="0 0 26.458 26.458" role="img" aria-label="Menu" focusable="false">
            <use href="#orb-wheel"/>
            <circle cx="13.229" cy="13.229" r="12.434" fill="url(#orb-orange)" mask="url(#orb-swirl)"/>
            <circle cx="13.229" cy="13.229" r="12.73" fill="none" stroke="url(#orb-b)" stroke-width="0.6"/>
            <path d="M9.8 8.8 L14.8 13.23 L9.8 17.66" fill="none" stroke="#fff7ec" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round"/>
            <path d="M15.2 17.66 H18.2" fill="none" stroke="#fff7ec" stroke-width="2.1" stroke-linecap="round"/>
          </svg>
        </span>
        <span class="fl-orb-gloss" aria-hidden="true"></span>
        <span class="fl-orb-edge" aria-hidden="true"></span>
      </button>
      <ul class="nav-links">
        <li class="nav-item" data-accent="green"><a class="btn btn-primary fl-tab" href="/">Overview</a></li>
        <li class="nav-item" data-accent="violet"><a class="btn btn-primary fl-tab" href="/docs/" aria-current="{'page' if slug is None else 'true'}">Docs</a></li>
        <li class="nav-item" data-accent="pink"><a class="btn btn-primary fl-tab" href="/releases.html">Releases</a></li>
        <li class="nav-item" data-accent="black"><a class="btn btn-primary fl-tab" href="https://github.com/fschutt/kraut-code">GitHub</a></li>
      </ul>
      <div class="nav-right">
        <button class="fl-menu-btn" type="button" aria-label="Open menu" aria-expanded="false" aria-controls="site-nav-panel">
          <span class="fl-menu-icon" aria-hidden="true"><span></span><span></span><span></span></span>
          <span class="fl-menu-label">Menu</span>
        </button>
      </div>
    </div>
  </header>
  <div class="nav-overlay" hidden></div>
  <aside class="mobile-menu" id="site-nav-panel" aria-label="Site navigation">
    <div class="fl-m" data-accent="green" role="group" aria-label="Overview">
      <a class="btn btn-primary fl-tab fl-m-head" href="/">Overview</a>
    </div>
    <div class="fl-m" data-accent="violet" role="group" aria-label="Docs">
      <a class="btn btn-primary fl-tab fl-m-head" href="/docs/" aria-current="{'page' if slug is None else 'true'}">Docs</a>
      <div class="fl-m-group">
        <p aria-hidden="true">Guides</p>
        <ul aria-label="Guides">
          <li><a href="/docs/setup">Setup &amp; Install</a></li>
          <li><a href="/docs/providers">Providers &amp; Keyring</a></li>
          <li><a href="/docs/sandboxing">Sandboxing &amp; Search</a></li>
          <li><a href="/docs/updates-and-signing">Updates &amp; Verification</a></li>
        </ul>
      </div>
    </div>
    <div class="fl-m" data-accent="pink" role="group" aria-label="Releases">
      <a class="btn btn-primary fl-tab fl-m-head" href="/releases.html">Releases</a>
      <div class="fl-m-group">
        <p aria-hidden="true">Downloads</p>
        <ul aria-label="Downloads">
          <li><a href="/releases.html#gui-binaries">Unified CLI + GUI</a></li>
          <li><a href="/releases.html#cli-binaries">CLI-Only Binaries</a></li>
          <li><a href="/releases.html#changelog">Changelog</a></li>
        </ul>
      </div>
    </div>
    <div class="fl-m" data-accent="black" role="group" aria-label="GitHub">
      <a class="btn btn-primary fl-tab fl-m-head" href="https://github.com/fschutt/kraut-code">GitHub</a>
    </div>
  </aside>

  <section class="docs-hero">
    <div class="container">
      <h1>{html.escape(title)}</h1>
    </div>
  </section>

  <main class="docs-main">
    <div class="container docs-layout">
      <aside class="docs-sidebar" aria-label="Documentation">
        <a class="docs-home" href="/docs/"{' aria-current="page"' if slug is None else ''}>All Docs</a>
        {sidebar_html(slug)}
      </aside>
      <article class="docs-content pd-content">
        {body_html}
        {pager_html}
      </article>
{toc_html}
    </div>
  </main>

  <footer role="contentinfo" class="docs-footer">
    <div class="container">
      <nav class="footer-links" aria-label="Pages of the site">
        <ul>
          <li><a href="/">Overview</a></li>
          <li><a href="/docs/">Docs</a></li>
          <li><a href="/releases.html">Releases</a></li>
          <li><a href="https://github.com/fschutt/kraut-code">GitHub</a></li>
        </ul>
      </nav>
    </div>
  </footer>
  <script src="/site-nav.js" defer></script>
  <script>{SPY_JS}{COPY_JS}</script>
</body>
</html>
"""


def sidebar_html(active_slug: str | None) -> str:
    by_slug = {s: (s, t) for s, t, _, _ in PAGES}
    placed: set[str] = set()
    lines: list[str] = []
    for group_name, slugs in NAV_GROUPS:
        lines.append(f'        <span class="docs-nav-group">{html.escape(group_name)}</span>')
        for s in slugs:
            if s in by_slug:
                placed.add(s)
                _, title = by_slug[s]
                cur = ' aria-current="page"' if s == active_slug else ""
                lines.append(f'        <a href="/docs/{s}"{cur}>{html.escape(title)}</a>')
    extras = [p for p in PAGES if p[0] not in placed]
    if extras:
        lines.append('        <span class="docs-nav-group">More</span>')
        for s, title, _, _ in extras:
            cur = ' aria-current="page"' if s == active_slug else ""
            lines.append(f'        <a href="/docs/{s}"{cur}>{html.escape(title)}</a>')
    return "\n".join(lines)


def group_of(slug: str) -> str:
    for group_name, slugs in NAV_GROUPS:
        if slug in slugs:
            return group_name
    return "Guide"


def scan_site_screenshots(site_root: pathlib.Path, *, strict: bool) -> list[str]:
    """Mirror azul-doc site_pictures::scan_pages: verify every screenshot reference and orphan."""
    shots_dir = site_root / "screenshots"
    on_disk = {
        f"/screenshots/{p.name}"
        for p in shots_dir.iterdir()
        if p.is_file() and p.suffix.lower() in {".png", ".jpg", ".jpeg", ".webp", ".svg"}
    }
    shown: set[str] = set()
    problems: list[str] = []
    for page in sorted(site_root.rglob("*.html")):
        text = page.read_text(encoding="utf-8")
        for m in re.finditer(r"/screenshots/[A-Za-z0-9._-]+", text):
            url = m.group(0)
            if url not in on_disk:
                problems.append(f"{page.relative_to(site_root)} references missing {url}")
            shown.add(url)
    for url in sorted(on_disk - shown):
        msg = f"{url} is on disk but no page displays it"
        if strict:
            problems.append(msg)
        else:
            print(f"warning: {msg}")
    return problems


def main() -> None:
    import sys

    strict = "--strict" in sys.argv
    version = read_workspace_version()
    SITE_DOCS.mkdir(parents=True, exist_ok=True)
    by_slug = {s: (s, t, d, c) for s, t, d, c in PAGES}
    ordered_slugs: list[str] = []
    for _, slugs in NAV_GROUPS:
        for s in slugs:
            if s in by_slug and s not in ordered_slugs:
                ordered_slugs.append(s)
    for s, _, _, _ in PAGES:
        if s not in ordered_slugs:
            ordered_slugs.append(s)

    cards = []
    for idx, slug in enumerate(ordered_slugs):
        _, title, summary, content = by_slug[slug]
        if content.startswith("guide:"):
            md = (GUIDE_DIR / content.removeprefix("guide:")).read_text(encoding="utf-8")
        else:
            md = content
        body, toc, _saw_shot = render_markdown(md, version=version)
        pager_parts = []
        if idx > 0:
            ps = ordered_slugs[idx - 1]
            _, pt, _, _ = by_slug[ps]
            pager_parts.append(
                f'<a class="prev" href="/docs/{ps}"><span>Previous</span><strong>← {html.escape(pt)}</strong></a>'
            )
        if idx + 1 < len(ordered_slugs):
            ns = ordered_slugs[idx + 1]
            _, nt, _, _ = by_slug[ns]
            pager_parts.append(
                f'<a class="next" href="/docs/{ns}"><span>Next</span><strong>{html.escape(nt)} →</strong></a>'
            )
        pager_html = (
            f'<nav class="docs-pager" aria-label="Pagination">{"".join(pager_parts)}</nav>'
            if pager_parts
            else ""
        )
        out_dir = SITE_DOCS / slug
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / "index.html").write_text(
            page_shell(
                slug=slug,
                group_name=group_of(slug),
                title=title,
                description=summary,
                body_html=body,
                toc=toc,
                pager_html=pager_html,
                version=version,
            ),
            encoding="utf-8",
        )
        cards.append(
            f'<a class="feature-card doc-card" href="/docs/{slug}">'
            f"<h3>{html.escape(title)}</h3><p>{html.escape(summary)}</p></a>"
        )

    index_body = '<div class="features-grid">' + "\n".join(cards) + "</div>"
    (SITE_DOCS / "index.html").write_text(
        page_shell(
            slug=None,
            group_name="Docs",
            title="Kraut Code Documentation",
            description="Plain-language guides for CLI flags, slash commands, providers, sandboxing, search, archiving, and document I/O.",
            body_html=index_body,
            toc=[],
            pager_html="",
            version=version,
        ),
        encoding="utf-8",
    )
    problems = scan_site_screenshots(ROOT / "site", strict=strict)
    print(f"Generated {len(ordered_slugs) + 1} HTML pages (v{version}) in {SITE_DOCS}")
    if problems:
        for p in problems:
            print(f"ERROR: {p}", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
