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
    ("updates-and-signing", "Updates & PQC Signing", "Auto-update, rollback, SHA-384 verification, and azlin-crypto Suite 4/3 signing.", "guide:updates-and-signing.md"),
    ("remote-control", "Remote Control & QR Pairing", "Direct LAN iroh pairing (kraut/companion/1), configurable relay, QR dialog, and Android APK.", "guide:companion-android.md"),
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
- `-p`, `--print`: headless non-interactive execution
- `--output-format text|json|stream-json`: Claude SDK-compatible JSON/NDJSON envelopes
- `--json-schema <schema>`: validate structured output and strip markdown fences in `result`
- `-c`, `--continue` / `-r`, `--resume [id]`: resume local JSONL sessions
- `--model <spec>`: Claude alias (`haiku`, `sonnet`, `opus`), `provider:model`, `auto`, or local GGUF/HF path
- `--effort low|medium|high|xhigh`: thinking effort
- `--max-turns <n>`, `--max-budget-usd <usd>`: safety caps
- `--bare`: skip connectors/auto-discovery overhead
- `--dangerously-skip-permissions`: bypass permission prompts

## Key Subcommands
- `kraut gui` — open the unified static Azul CPU GUI (Sessions, Archive, Voice, QR Pairing)
- `kraut remote-control --relay <off|default|https://url>` — generate an `azrv2` pairing offer & QR code
- `kraut docs [topic]` — read built-in offline guides in the terminal
- `kraut usage --retro` — local spend breakdown & cheaper-model analysis
- `kraut update --check` / `kraut sign setup` — SHA-384 verified updates & PQC release signing
- `kraut mcp`, `kraut plugin` (`plugins`), `kraut stop` (`kill`), `kraut update` (`upgrade`)
""",
    ),
    (
        "commands",
        "Slash Commands",
        "All 110 visible + 8 hidden slash commands inside Kraut Code.",
        """# Slash Commands

Press `/` in the TUI to open the fuzzy, dynamically resized command palette. Kraut Code ships all 104 visible Claude Code slash commands plus Kraut additions (`/providers`, `/search`, `/kev`, `/keys`, `/archive`, `/about`).

## Highlights
- **Session**: `/clear`, `/compact`, `/context`, `/autocompact`, `/resume`, `/rewind`, `/fork`, `/rename`, `/export`, `/diff`, `/plan`, `/btw`, `/recap`
- **Config & UI**: `/config`, `/model`, `/effort`, `/fast`, `/theme`, `/focus`, `/scroll-speed`, `/output-style`, `/permissions`, `/hooks`, `/mcp`, `/skills`, `/plugin`, `/keybindings`, `/privacy-settings`, `/terminal-setup`
- **Account & Info**: `/status`, `/login`, `/logout`, `/keys`, `/usage`, `/insights`, `/doctor`, `/changelog`, `/upgrade`, `/help` (with **Docs** tab), `/about` (with live SHA-384)
- **Desktop, Voice & Mobile**: `/desktop` (`kraut gui`), `/voice` (Azul `Speech` push-to-talk in GUI), `/remote-control` (direct iroh LAN QR dialog)
- **Skills**: `/init`, `/code-review`, `/security-review`, `/simplify`, `/verify`, `/run`, `/batch`, `/deep-research`, and more
""",
    ),
    (
        "headless",
        "Headless & SDK Print Mode",
        "Using kraut -p, --output-format json/stream-json, and --json-schema in CI.",
        """# Headless & SDK Print Mode

```sh
kraut -p --model haiku "Summarize the latest commit"
kraut -p --output-format json --no-session-persistence "Reply OK"
kraut -p --output-format stream-json --verbose "Inspect Cargo.toml"
```

## JSON Envelope Parity
`--output-format json` emits the Claude Code SDK envelope (`type`, `subtype`, `is_error`, `duration_ms`, `duration_api_ms`, `num_turns`, `result`, `structured_output`, `stop_reason`, `terminal_reason`, `session_id`, `total_cost_usd`, `usage`, `modelUsage`, `permission_denials`, `uuid`, plus `provider` and `model`).

## Streaming NDJSON
`--output-format stream-json` emits `system` (`init`), `assistant` (`text` / `thinking` / `tool_use`), `user` (`tool_result`), and `result` (`success` / `error`) lines.
""",
    ),
    (
        "hooks",
        "Hooks",
        "Automate shell checks around tool calls and session lifecycle events.",
        """# Hooks

Configure hooks in `.claude/settings.json` or `~/.claude/settings.json`. Kraut Code supports pre-tool, post-tool, setup, and session-start hooks, plus `--include-hook-events` for stream-json tooling.

Inspect configured hooks anytime with `/hooks`.
""",
    ),
    (
        "mcp",
        "MCP Servers",
        "Connect Model Context Protocol servers across Claude, OMP, and Pi configs.",
        """# MCP Servers

Kraut Code reads MCP definitions from `.mcp.json`, `.claude/settings.json`, `~/.omp/agent/mcp.json`, and `--mcp-config <file-or-json>`.

```sh
kraut mcp list
kraut mcp add my-server -- npx -y @modelcontextprotocol/server-filesystem .
```

Pass `--strict-mcp-config` to ignore ambient configs and inspect active servers/tools with `/mcp`.
""",
    ),
    (
        "memory",
        "Memory & Context Files",
        "CLAUDE.md, AGENTS.md, and workspace instruction discovery.",
        """# Memory & Context Files

Kraut Code automatically discovers `CLAUDE.md`, `AGENTS.md`, and directory-scoped instructions from your repository and `~/.claude/`. Use `/memory` to inspect loaded context files and `/init` to generate a concise starter `CLAUDE.md`.
""",
    ),
    (
        "model-config",
        "Model Configuration & Auto Routing",
        "Aliases, provider prefixes, effort levels, caching, and Kev-0.6B auto routing.",
        """# Model Configuration & Auto Routing

Select any model with `--model` or `/model`:
- Claude aliases: `haiku`, `sonnet`, `opus`
- OpenCode-style prefixes: `anthropic:...`, `openrouter:...`, `groq:...`, `venice:...`, `zai:...`, `hetzner:...`, `ollama:...`, `hf:...`
- Auto pool: `--model auto` or `--model ant:auto:opus-4-6,sonnet-4-6` (uses Kev-0.6B opt-in classifier with deterministic fallback; security/review tasks always escalate to the strongest model)
- Extended caching: `--cache-ttl 1h`

See `/docs/providers` for all 32 supported providers.
""",
    ),
    (
        "plugins",
        "Plugins & Skills",
        "Load Claude, OMP, and Pi plugins, SKILL.md files, and custom commands.",
        """# Plugins & Skills

Kraut Code auto-discovers plugins from `--plugin-dir`, `--plugin-url`, `.claude/plugins/`, and external `SKILL.md` skills from OMP/Pi directories.

```sh
kraut plugin list
kraut plugins marketplace list
```

Reload dynamically inside a session with `/reload-plugins` or `/reload-skills`.
""",
    ),
    (
        "env-vars",
        "Environment Variables",
        "Environment variables controlling auth, relays, search, updates, and debugging.",
        """# Environment Variables

| Variable | Purpose |
| --- | --- |
| `ANTHROPIC_API_KEY` | Anthropic API key (prefer OS keyring via `kraut auth`) |
| `BRAVE_API_KEY` | Brave Search API key for WebSearch |
| `KRAUT_IROH_RELAY` | `off` (default LAN only), `default` (n0 testing relay), or custom `https://` URL |
| `KRAUT_CDP_URL` | Local Chrome DevTools endpoint (default `http://127.0.0.1:9222`) |
| `DISABLE_AUTOUPDATER=1` / `KRAUT_NO_AUTO_UPDATE=1` | Disable background release checks |
| `KRAUT_NO_GUI=1` | Fetch CLI-only binary in `install.sh` |
""",
    ),
    (
        "keybindings",
        "Keybindings",
        "Keyboard shortcuts for transcript scrolling, modals, and mode switching.",
        """# Keybindings

- `Shift+Tab`: cycle permission mode (`manual` → `acceptEdits` → `plan` → `bypassPermissions`)
- `Ctrl+C`: clear draft / interrupt active turn / exit on double press
- `/`: open fuzzy command palette
- `Esc`: close modal or revert live `/theme` preview
- `PageUp` / `PageDown` / mouse wheel: scroll modals & docs (native terminal text selection stays enabled)

Open `/keybindings` or `/help` → `Keybindings` in the TUI.
""",
    ),
    (
        "interactive-mode",
        "Interactive TUI Mode",
        "Scrolling welcome header, markdown rendering, drag-and-drop, and focus mode.",
        """# Interactive TUI Mode

Kraut Code's `ratatui` TUI keeps mouse capture disabled so native click-drag text selection works everywhere. Dragging files into the terminal automatically unescapes and attaches their paths.

The welcome header scrolls with the transcript during active coding so you keep full vertical space. Toggle compact density with `/focus` or `/config`.
""",
    ),
    (
        "output-styles",
        "Output Styles",
        "Switch between default, concise, explanatory, and learning response styles.",
        """# Output Styles

Run `/output-style` to cycle, or pass an explicit name:
- `/output-style default`
- `/output-style concise`
- `/output-style explanatory`
- `/output-style learning`
""",
    ),
    (
        "security",
        "Security Posture",
        "Zero unsafe Rust, zero non-test panics, OS keyring, sandboxing, and PQC signing.",
        """# Security Posture

- `#![forbid(unsafe_code)]` across every crate.
- Non-test `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, and `unreachable!` denied via clippy.
- API keys stored in the OS keyring / Keychain — never printed or written into logs.
- Shell commands sandboxed with macOS Seatbelt or Linux Bubblewrap (see `/docs/sandboxing`).
- Release integrity verified with `.sha384` sidecars and `azlin-crypto` Suite 4 → Suite 3 post-quantum signatures (see `/docs/updates-and-signing`).
""",
    ),
    (
        "data-usage",
        "Data Usage & Privacy",
        "100% local-first: zero telemetry, local JSONL sessions, and user-controlled archiving.",
        """# Data Usage & Privacy

Kraut Code sends no telemetry. Conversation transcripts, usage logs (`~/.kraut/usage.jsonl`), and pairing offers (`~/.kraut/companion-offer.txt`) remain on your machine unless you explicitly send prompts to your chosen model provider or push archives to your own private Git repo.

Inspect your live posture anytime with `/privacy-settings`.
""",
    ),
    (
        "errors",
        "API Errors & Recovery",
        "Interactive API error modal, automatic key detection, and rate-limit guidance.",
        """# API Errors & Recovery

When a provider returns an auth (`401`/`403`), billing, or rate-limit (`429`) error, Kraut Code opens an interactive recovery modal where you can paste a new API key straight into the OS keyring (provider auto-detected from key prefix like `sk-ant-...`), switch providers, or review stale/duplicate keys.
""",
    ),
    (
        "changelog",
        "Changelog & Releases",
        "Release history, SHA-384 sidecars, and upgrade instructions.",
        """# Changelog & Releases

Download signed binaries and view full release notes at [krautcode.app/releases.html](/releases.html) or on [GitHub Releases](https://github.com/fschutt/kraut-code/releases).

Check for updates locally with `/upgrade` or `kraut update --check`.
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
        "Self-Hosted & Azlin Integration",
        "Run Kraut Code with local models, self-hosted iroh relays, and Azlin (azlin.io) crates.",
        """# Self-Hosted & Azlin Integration

Kraut Code is designed for self-hosted and local-first setups, reusing crates from `azul` / `azlin.io` directly:

## Already Integrated
- **PQC release signing**: `azlin-crypto` Suite 4 (`root-1024`) → Suite 3 (`strong-1024`).
- **Direct LAN / Relay pairing**: `azlin-review-link` (`kraut/companion/1`) + `azul` `iroh` feature (`KRAUT_IROH_RELAY=off|default|azlin|https://your-relay`, falling back to `AZMEET_RELAY` and `~/.azlin/config.json` `endpoints.relay`).
- **QR codes**: `azlin-appkit::qr::QrCode` in CLI, TUI, and desktop GUI.
- **Voice dictation**: `azul::speech::Speech` push-to-talk in `kraut gui`.
- **Site / app shipping (`kraut ship`)**: delegates directly to `azproxy deploy <folder> --site <host> --network <net>` (so secret scanning via `azlin-keyfind`, `.sdt` signing, and SSH rollout stay inside `azproxy`).
- **Azlin Drive encrypted archive backup (`kraut archive --azlin`)**: reuses `azlin-cloud-kit` (`AzlinSession`) and `azlin-storage::sigv4` directly to upload session `.zip` archives to S3-compatible Azlin Drives (`AZLIN_S3_ENDPOINT` or `~/.azlin/config.json` `endpoints.s3`, `AZLIN_S3_BUCKET`, keyring account `azlin-drive-session`).
- **Native AWS SigV4 for Bedrock**: reuses `azlin-storage::sigv4::sign` directly (`crates/kraut-core/src/providers/bedrock.rs`).

```sh
kraut ship ./dist --site app.example.org --network prod
kraut ship ./dist --site app.example.org --network prod --percent 0 --acme --dry-run
kraut archive --azlin --azlin-bucket my-drive-bucket
```

## Ready for Next Integrations (`../azul/libs/`)
- `azlin-sync-node`: compare-and-swap append logs for multi-device session sync.
- `azlin-azrun` / `azlin-azci`: self-hosted WASIX app hosting and CI runner workflows.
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
    ("Daily Coding", ["headless", "model-config", "output-styles", "memory", "hooks", "mcp", "plugins"]),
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
    "headless": "usage",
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
    in_list = False
    in_table = False

    def close_blocks() -> None:
        nonlocal in_list, in_table
        if in_list:
            out.append("</ul>")
            in_list = False
        if in_table:
            out.append("</tbody></table></div>")
            in_table = False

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
            if in_table:
                close_blocks()
            if not in_list:
                out.append("<ul>")
                in_list = True
            out.append(f"<li>{inline(s[2:])}</li>")
        elif re.match(r"^\d+\.\s+", s):
            if in_table:
                close_blocks()
            if not in_list:
                out.append("<ul>")
                in_list = True
            out.append(f"<li>{inline(re.sub(r'^\\d+\\.\\s+', '', s))}</li>")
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
    crumb = (
        f'<p class="docs-breadcrumb"><a href="/docs/">Docs</a> · {html.escape(group_name)} · v{html.escape(version)}</p>'
        if slug is not None
        else f'<p class="docs-breadcrumb">Kraut Code Documentation · v{html.escape(version)}</p>'
    )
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
        <li class="nav-item" data-accent="blue"><a class="btn btn-primary fl-tab" href="/features.html">Features</a></li>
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
    <div class="fl-m" data-accent="blue" role="group" aria-label="Features">
      <a class="btn btn-primary fl-tab fl-m-head" href="/features.html">Features</a>
      <div class="fl-m-group">
        <p aria-hidden="true">CLI Reference</p>
        <ul aria-label="CLI Reference">
          <li><a href="/features.html#core-session">Core Session &amp; Modes</a></li>
          <li><a href="/features.html#models-providers">Models &amp; Providers</a></li>
          <li><a href="/features.html#sandboxing-permissions">Sandboxing &amp; Permissions</a></li>
          <li><a href="/features.html#sessions-archive">Sessions, Archive &amp; Backup</a></li>
        </ul>
      </div>
    </div>
    <div class="fl-m" data-accent="violet" role="group" aria-label="Docs">
      <a class="btn btn-primary fl-tab fl-m-head" href="/docs/" aria-current="{'page' if slug is None else 'true'}">Docs</a>
      <div class="fl-m-group">
        <p aria-hidden="true">Guides</p>
        <ul aria-label="Guides">
          <li><a href="/docs/setup">Setup &amp; Install</a></li>
          <li><a href="/docs/providers">Providers &amp; Keyring</a></li>
          <li><a href="/docs/sandboxing">Sandboxing &amp; Search</a></li>
          <li><a href="/docs/updates-and-signing">Updates &amp; PQC Signing</a></li>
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
      {crumb}
      <h1>{html.escape(title)}</h1>
      <p class="docs-hero-lead">{html.escape(description)}</p>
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
          <li><a href="/features.html">Features</a></li>
          <li><a href="/docs/">Docs</a></li>
          <li><a href="/releases.html">Releases</a></li>
          <li><a href="https://github.com/fschutt/kraut-code">GitHub</a></li>
          <li><a href="/fonts/CalmetUI-SourceSerif4-OFL.txt">Font License</a></li>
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
        body, toc, saw_shot = render_markdown(md, version=version)
        shot_key = PAGE_DEFAULT_SHOT.get(slug, "archive")
        if not saw_shot and shot_key in SHOTS:
            body = render_figure(shot_key) + "\n" + body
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
        thumb_src, _, thumb_alt = SHOTS.get(shot_key, SHOTS["archive"])
        if not (ROOT / "site" / thumb_src.lstrip("/")).is_file():
            thumb_src, _, thumb_alt = SHOTS["archive"]
        cards.append(
            f'<a class="feature-card doc-card" href="/docs/{slug}">'
            f'<img class="doc-card-thumb" src="{thumb_src}" alt="{html.escape(thumb_alt)}" loading="lazy" />'
            f"<h3>{html.escape(title)}</h3><p>{html.escape(summary)}</p></a>"
        )

    index_body = (
        "<p>Complete documentation rewritten for Kraut Code — compatible with Claude Code "
        "workflows, plus 32 providers, OS keyring auth, sandboxing, session archiving, "
        "PQC signing, and direct LAN iroh QR pairing. Browse offline anytime via "
        "<code>kraut docs</code> or <code>/help</code> → <strong>Docs</strong>.</p>"
        '<div class="features-grid">' + "\n".join(cards) + "</div>"
    )
    (SITE_DOCS / "index.html").write_text(
        page_shell(
            slug=None,
            group_name="Docs",
            title="Kraut Code Documentation",
            description="Guides, screenshots, CLI flags, slash commands, providers, and security posture.",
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
