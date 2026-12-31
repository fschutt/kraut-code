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


def render_markdown(md: str) -> str:
    """Minimal safe Markdown -> HTML converter for doc pages."""
    lines = md.strip().splitlines()
    out: list[str] = []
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

    for raw in lines:
        s = raw.strip()
        if s.startswith("```"):
            close_blocks()
            if in_code:
                out.append(f'<pre class="snippet"><code>{html.escape(chr(10).join(code_buf))}</code></pre>')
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
            close_blocks()
            out.append(f"<h1>{inline(s[2:])}</h1>")
        elif s.startswith("## "):
            close_blocks()
            out.append(f"<h2>{inline(s[3:])}</h2>")
        elif s.startswith("### "):
            close_blocks()
            out.append(f"<h3>{inline(s[4:])}</h3>")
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
        out.append(f'<pre class="snippet"><code>{html.escape(chr(10).join(code_buf))}</code></pre>')
    return "\n".join(out)


def page_shell(title: str, description: str, body_html: str) -> str:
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
  <header class="site-nav">
    <div class="container">
      <a class="brand" href="/">
        <span>Kraut Code</span>
      </a>
      <nav>
        <a href="/">Overview</a>
        <a href="/features.html">Features</a>
        <a href="/docs/" class="active">Docs</a>
        <a href="/releases.html">Releases</a>
        <a href="https://github.com/fschutt/kraut-code">GitHub</a>
      </nav>
    </div>
  </header>

  <main class="docs-main">
    <div class="container docs-layout">
      <aside class="docs-sidebar">
        <a class="docs-home" href="/docs/">All Docs</a>
        {sidebar_html()}
      </aside>
      <article class="docs-content">
        {body_html}
      </article>
    </div>
  </main>

  <footer>
    <div class="container">
      <span>Kraut Code · MIT License · Set in Calmet UI</span>
      <span>
        <a href="/docs/">Docs</a> ·
        <a href="/features.html">Features</a> ·
        <a href="/releases.html">Releases</a> ·
        <a href="https://github.com/fschutt/kraut-code">GitHub</a>
      </span>
    </div>
  </footer>
</body>
</html>
"""


def sidebar_html() -> str:
    return "\n".join(
        f'        <a href="/docs/{slug}">{html.escape(title)}</a>'
        for slug, title, _, _ in PAGES
    )


def main() -> None:
    SITE_DOCS.mkdir(parents=True, exist_ok=True)
    cards = []
    for slug, title, summary, content in PAGES:
        if content.startswith("guide:"):
            md = (GUIDE_DIR / content.removeprefix("guide:")).read_text(encoding="utf-8")
        else:
            md = content
        body = render_markdown(md)
        out_dir = SITE_DOCS / slug
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / "index.html").write_text(
            page_shell(title, summary, body), encoding="utf-8"
        )
        cards.append(
            f'<a class="feature-card doc-card" href="/docs/{slug}">'
            f"<h3>{html.escape(title)}</h3><p>{html.escape(summary)}</p></a>"
        )

    index_body = (
        "<h1>Kraut Code Documentation</h1>"
        "<p>Mirrored and rewritten for Kraut Code — compatible with Claude Code workflows, "
        "plus 32 providers, OS keyring auth, sandboxing, session archiving, PQC signing, "
        "and direct LAN iroh QR pairing. Browse offline anytime via <code>kraut docs</code> "
        "or <code>/help</code> → <strong>Docs</strong>.</p>"
        '<div class="features-grid">' + "\n".join(cards) + "</div>"
    )
    (SITE_DOCS / "index.html").write_text(
        page_shell("Documentation", "Complete documentation for Kraut Code.", index_body),
        encoding="utf-8",
    )
    print(f"Generated {len(PAGES) + 1} HTML pages in {SITE_DOCS}")


if __name__ == "__main__":
    main()
