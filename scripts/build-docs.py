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
    ("setup", "Installation", "Install Kraut Code, verify SHA-384, and run your first session.", "guide:getting-started.md"),
    (
        "api-keys",
        "API Key Management",
        "Keep API keys in your OS keyring and let Kraut match each model to its key automatically.",
        """# API Key Management

Kraut Code stores provider API keys in your operating system keyring (macOS Keychain, Windows Credential Manager, or Linux Secret Service) instead of leaving plaintext tokens scattered in dotfiles or shell histories.

## Why Keyring Storage Matters
- Keys are encrypted by your OS and never written into session transcripts, logs, or settings files.
- Child shells run inside the sandbox have provider API keys scrubbed automatically so agentic tools cannot accidentally leak them.
- One key vault covers all 32 built-in providers — you never need to juggle `export` statements in `.bashrc` or `.zshrc`.

## Adding & Inspecting Keys
```sh
kraut auth
```
Inside the TUI, run `/keys` to:
- Paste a new API key (Kraut detects the provider automatically from common prefixes like `sk-ant-...`, `sk-or-...`, or `AIza...` and saves it straight to the keyring).
- Spot duplicate, stale, or plaintext keys sitting on disk or in environment variables.
- Clean up old tokens without touching your active setup.

## How Keys Are Matched to Models (Including Auto-Routing)
Whenever you select a model — directly with `--model` or dynamically through `--model auto` — Kraut resolves the prefix to its canonical provider ID (for example, `ant:` → `anthropic`, `oai:` → `openai`, `or:` → `openrouter`, `google:` → `gemini`).

Kraut then looks up the credential for **that specific provider** in this order:
1. Explicit key or `apiKeyEnv` reference in `~/.kraut/providers.json`
2. Provider environment variable (such as `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, `GROQ_API_KEY`, etc.)
3. OS keyring entry stored under the canonical provider ID
4. For Anthropic only: legacy fallback files (`~/.config/kraut/key`, `~/.config/mini-cc/key`) or `apiKeyHelper`

Because the keyring lookup is keyed strictly by provider ID, `--model auto` only adds cloud providers you actually have a working key for, and it always pairs each chosen model with that provider's own key — never mixing credentials across endpoints.

## Recovery on Auth or Rate-Limit Errors
If a provider returns `401`, `402`, or `429`, Kraut opens an interactive recovery dialog so you can paste a fresh key straight into the keyring or switch to another configured provider without losing your session.

See [Model Configuration](/docs/model-config) for the full list of providers, prefixes, and sample models.
""",
    ),
    ("sessions-and-archive", "Sessions & Archive", "Resume, fork, export, OpenCode/Kimi scanning, base64 deduplication, and GUI hub.", "guide:sessions-and-archive.md"),
    (
        "costs",
        "API Cost Optimization",
        "Cut token spend with prompt caching, read deduplication, auto-routing, effort tuning, and retro analysis.",
        """# API Cost Optimization

Kraut Code tracks every completed turn locally in `~/.kraut/usage.jsonl` — token counts, cache reads/writes, provider, model, and estimated USD cost — with nothing uploaded anywhere. Use that data to cut API spend without slowing down real engineering work.

## 1. Pick the Right Effort Level
Reasoning depth directly drives output tokens. Tune it with `--effort` or `/effort`:
- Use `low` or `medium` for straightforward edits, renames, and lookups.
- Keep `high` (default) for multi-file refactors and debugging.
- Reserve `xhigh` or `max` for architecture design and tricky security reviews.

## 2. Route Routine Work Automatically
Use `--model auto` (or a pool like `--model ant:auto:opus-4-6,sonnet-4-6,haiku`) so simpler prompts go to faster, cheaper, or local models while code reviews and security-sensitive tasks stay on your strongest model. See [Model Configuration](/docs/model-config#auto-routing-and-pools).

## 3. Analyze Past Sessions With `--retro`
```sh
kraut usage --retro
```
Scans your local session history, groups past prompts by complexity (never downgrading code review or security work), estimates how much cheaper models would have saved, and writes `~/.kraut/routing-profile.json` for `--model auto`.

## 4. Take Advantage of Caching & Deduplication
- **Read deduplication**: unchanged files already loaded in the session are not re-sent.
- **Extended prompt caching**: pass `--cache-ttl 1h` on supported Anthropic models when taking longer pauses between turns.
- **Live pricing cache**: Kraut refreshes model pricing locally into `~/.kraut/pricing-cache.json` so spend estimates stay current.

## 5. Compact & Archive Long Sessions
- Run `/compact` when a thread grows long to summarize older turns and cut per-turn input tokens.
- Run `/context` to see which system prompts, tools, or files are eating your context window.
- Set safety caps with `--max-turns <n>` and `--max-budget-usd <usd>` on automated runs.

## Inspecting Spend
- **`/overview`** — combined snapshot of sessions, spend, and archive health.
- **`/usage`** (aliases `/cost`, `/stats`) — current session tokens and cache hits, Today / 7d / Month / All-time totals, provider cost-share bar, and **By Provider** / **By Model** breakdowns.
- **`kraut usage`** — terminal summary (honors `NO_COLOR=1`); add `--json` for scripts.
""",
    ),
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
When you open a folder for the first time, Kraut Code shows a trust prompt (`Yes, I trust this folder` / `No, exit`). Trust decisions are stored locally and can be reset at any time.

## Permission Modes (`Shift+Tab` or `/permissions`)
- `manual` (default): prompts before risky tool calls.
- `acceptEdits`: auto-accepts file edits inside the workspace while still confirming shell commands.
- `plan`: read-only planning mode for exploring and designing before edits.
- `auto`: automatically approves routine workspace actions while still gating risky calls.
- `dontAsk`: denies anything not explicitly allow-listed instead of prompting.
- `bypassPermissions` (`--dangerously-skip-permissions`): skips confirmation prompts — use only in trusted folders or sandboxes.

## Allow / Deny Rules
Kraut Code reads Claude-compatible rules from `.kraut/settings.local.json`, `.kraut/settings.json`, `.claude/settings.local.json`, `.claude/settings.json`, and `~/.claude/settings.json`:
- `--allowedTools "Read,Grep,Bash(git status)"`
- `--disallowedTools "Bash(rm -rf *)"`

Use `/permissions` in the TUI to inspect active rules and modes, or `/fewer-permission-prompts` to suggest scoped allow-list rules from your session history. See [Permission Modes](/docs/permission-modes) for a side-by-side comparison and [Sandboxing & Search](/docs/sandboxing) for OS-level isolation.
""",
    ),
    (
        "permission-modes",
        "Permission Modes",
        "Compare manual, acceptEdits, plan, auto, dontAsk, and bypassPermissions modes.",
        """# Permission Modes

Cycle modes interactively with `Shift+Tab`, open `/permissions`, or pass `--permission-mode <mode>`.

## Mode Comparison
| Mode | File Edits | Shell Commands | Best For |
| --- | --- | --- | --- |
| `manual` | Ask | Ask | Default safe interactive coding |
| `acceptEdits` | Allow in workspace | Ask | Rapid refactors |
| `plan` | Read-only | Read-only | Exploring and designing before edits |
| `auto` | Auto for routine edits | Auto for safe checks | Flowing with fewer prompts |
| `dontAsk` | Allow-listed only | Allow-listed only | Strict non-interactive policies |
| `bypassPermissions` | Allow | Allow | Trusted containers or sandboxes |

See [Permissions & Folder Trust](/docs/permissions) for allow/deny rules and [Sandboxing & Search](/docs/sandboxing) for OS-level containment.
""",
    ),
    (
        "settings",
        "Settings & Configuration",
        "Settings layering across Kraut and Claude config files without storing plaintext keys.",
        """# Settings & Configuration

Kraut Code reads compatible JSON settings in layered order from lowest to highest precedence.

## Precedence Order
1. `~/.claude/settings.json` (user Claude defaults)
2. `~/.kraut/settings.json` (user Kraut defaults)
3. `.claude/settings.json` (project shared Claude config)
4. `.kraut/settings.json` (project shared Kraut config)
5. `.claude/settings.local.json` and `.kraut/settings.local.json` (git-ignored local overrides)
6. `--settings <file-or-json>` (CLI override for one run)

Control which layers load with `--setting-sources user,project,local`, or inspect and toggle UI preferences interactively with `/config`.

## Example `settings.json`
```json
{
  "outputStyle": "concise",
  "effort": "high"
}
```

API keys are never written into settings files — see [API Key Management](/docs/api-keys).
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
- `kraut ship` *(CLI subcommand)* — publish built sites or release artifacts to your configured deployment target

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
- `/voice` — in the TUI, shows how to launch dictation; in `kraut gui`, use the **Dictate (Voice)** button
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
        "Automate shell checks around tool calls and lifecycle events.",
        """# Hooks

Hooks let you run your own shell commands automatically before or after tools execute, or during setup and maintenance runs. Use them for formatting, linting, audit logging, or blocking risky edits with your own policy script.

## Config Locations
Kraut Code loads hooks from:
- `~/.claude/settings.json` and `~/.kraut/settings.json` (user-level)
- `.claude/settings.json`, `.kraut/settings.json`, and `settings.local.json` (project-level)
- Plugin-bundled `hooks/hooks.json` files

## Lifecycle Events
- `PreToolUse` — runs before a tool executes (can inspect or block the call)
- `PostToolUse` — runs after a tool finishes (formatting, checks, notifications)
- `Setup`, `Maintenance`, `SessionStart` — run when launching with `--init`, `--init-only`, or `--maintenance`

## Example Configuration
```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "type": "command",
        "command": "python3 ./scripts/check-command.py",
        "timeout": 10
      }
    ]
  }
}
```

Hook commands receive JSON on stdin containing `hook_event_name`, `tool_name`, and `tool_input`. Returning **exit code `2`** blocks the tool call and feeds stderr back to the model.

Run `/hooks` inside the TUI to see all loaded hooks for your workspace.
""",
    ),
    (
        "mcp",
        "MCP Servers",
        "Connect Model Context Protocol servers across Claude, OMP, and Pi configs.",
        """# MCP Servers

Model Context Protocol (MCP) lets Kraut Code connect to external tools, databases, and APIs over a standard interface. Kraut automatically picks up existing configs from Claude Code as well as OMP and Pi (two other open coding harnesses).

## Config Locations
Kraut Code discovers MCP server definitions from:
- `~/.claude.json`
- `~/.omp/agent/mcp.json` and `~/.pi/agent/mcp.json`
- `<cwd>/.mcp.json` and `<cwd>/.claude/mcp.json`
- `<cwd>/.omp/mcp.json` and `<cwd>/.omp/agent/mcp.json`
- `--mcp-config <file-or-json>` passed on the command line

Pass `--strict-mcp-config` to ignore ambient config files and load only what you explicitly provide.

## Example `.mcp.json`
```json
{
  "mcpServers": {
    "filesystem": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."]
    },
    "internal-api": {
      "type": "http",
      "url": "https://mcp.example.internal/sse",
      "headers": {
        "Authorization": "Bearer ${MCP_TOKEN}"
      }
    }
  }
}
```

## Managing Servers From the CLI
```sh
kraut mcp list
kraut mcp add fs -s project -- npx -y @modelcontextprotocol/server-filesystem .
kraut mcp add docs -t http https://mcp.example.internal/mcp
kraut mcp add-json custom '{"command":"node","args":["server.js"]}'
kraut mcp add-from-claude-desktop
```

Inside the TUI, run `/mcp` to inspect connected servers and available tools.
""",
    ),
    (
        "memory",
        "Memory & Context Files",
        "CLAUDE.md, KRAUT.md, AGENTS.md, and workspace instruction discovery.",
        """# Memory & Context Files

Kraut Code automatically reads project and user instruction files so you do not have to repeat build commands, conventions, or repo constraints in every prompt.

## Discovered Files
Kraut walks up from your current working directory to the repository root looking for:
- `CLAUDE.md` and `.claude/CLAUDE.md`
- `CLAUDE.local.md` (git-ignored personal overrides)
- `KRAUT.md`
- `AGENTS.md`

Plus user-level defaults:
- `~/.claude/CLAUDE.md`
- `~/.kraut/KRAUT.md`

Pass `--bare` to skip automatic instruction discovery when running isolated one-off commands.

## Example `CLAUDE.md`
```markdown
# Project Notes
- Run checks with `cargo test --workspace`
- Keep edits minimal and avoid introducing `unsafe`
- Generated docs live under `site/docs/` — rebuild with `python3 scripts/build-docs.py`
```

## Commands
- `/memory` — inspect and edit the loaded `CLAUDE.md` / `KRAUT.md` memory files.
- `/init` — scan the repository and generate a starter `CLAUDE.md`.
""",
    ),
    (
        "model-config",
        "Model Configuration",
        "All 32 built-in providers, model prefixes, effort levels, caching, and auto-routing pools.",
        """# Model Configuration

Pick any model at startup with `--model`, override the provider with `--provider`, or switch mid-session with `/model`. Kraut supports both `provider:model` and `provider/model` syntax, plus `--fallback-model` if your primary model fails.

## Selecting a Model
```sh
kraut --model sonnet
kraut --model hetzner:glm-5.3
kraut --model openrouter:deepseek/deepseek-r1
kraut --model hf:gemma --auto-install
```

Short Claude aliases (`haiku`, `sonnet`, `opus`, `fable`) resolve directly to Anthropic.

## Thinking Effort
Adjust reasoning depth with `--effort` on the CLI or `/effort` in the TUI:
- `low` — fastest, lowest token spend
- `medium` — balanced for quick tasks
- `high` *(default)* — strong planning and multi-file edits
- `xhigh` — deeper analysis on supported models
- `max` — maximum thinking budget (`32,768` tokens)

## Prompt Caching
Pass `--cache-ttl 1h` when taking longer pauses between turns on Anthropic models that support extended prompt caching.

## Auto-Routing & Pools
Instead of hard-coding one model for everything, you can pass `--model auto` or define an explicit pool:
```sh
kraut --model auto
kraut --model ant:auto:opus-4-6,sonnet-4-6,haiku
kraut --model auto:venice:z-ai-glm-5-3,venice:z-ai-glm-5-3-flash
```

Here is what happens behind the scenes:
- **Configured-key filtering**: `--model auto` builds its candidate pool only from providers that already have a working API key in your OS keyring or environment, plus any actually installed local Ollama / Hugging Face models. See [API Key Management](/docs/api-keys) for how keys are matched to each provider.
- **Complexity classification**: Kraut classifies each prompt using the optional local **Kev-0.6B** decision model (configured with `/kev`), falling back to a deterministic rule-based classifier if Kev is not installed.
- **Safety escalation**: code review, architecture, and security tasks always escalate to the strongest model in your pool instead of being downgraded to a cheaper one.
- **Retro profiles**: run `kraut usage --retro` to tune routing weights from your own past sessions (see [API Cost Optimization](/docs/costs)).

## Built-In Providers & Prefixes (32)
Each prefix below can be used as `prefix:model` (or `prefix/model`). Short aliases are shown in parentheses.

### Cloud Frontier
- `anthropic:` (`ant:`, `claude:`) — Anthropic · env: `KRAUT_API_KEY`, `ANTHROPIC_API_KEY`
  - Sample models: `claude-opus-4-6`, `claude-sonnet-4-6`, `claude-haiku-4-5-20251001`
- `openai:` (`oai:`) — OpenAI · env: `OPENAI_API_KEY`
  - Sample models: `gpt-5`, `gpt-5-mini`, `gpt-4.1`, `o3`, `o4-mini`
- `gemini:` (`gem:`, `google:`) — Google Gemini · env: `GEMINI_API_KEY`, `GOOGLE_API_KEY`
  - Sample models: `gemini-2.5-pro`, `gemini-2.5-flash`, `gemini-2.0-flash`
- `xai:` (`x-ai:`) — xAI · env: `XAI_API_KEY`
  - Sample models: `grok-3`, `grok-3-mini`, `grok-code-fast-1`
- `mistral:` — Mistral AI · env: `MISTRAL_API_KEY`
  - Sample models: `mistral-large-latest`, `codestral-latest`, `devstral-small-latest`
- `deepseek:` (`ds:`) — DeepSeek · env: `DEEPSEEK_API_KEY`
  - Sample models: `deepseek-chat`, `deepseek-reasoner`

### Multi-Model & Fast Inference
- `openrouter:` (`or:`) — OpenRouter · env: `OPENROUTER_API_KEY`
  - Sample models: `anthropic/claude-sonnet-4`, `openai/gpt-5`, `google/gemini-2.5-pro`, `deepseek/deepseek-r1`
- `groq:` — Groq · env: `GROQ_API_KEY`
  - Sample models: `llama-3.3-70b-versatile`, `qwen/qwen3-32b`, `deepseek-r1-distill-llama-70b`
- `together:` (`together-ai:`) — Together AI · env: `TOGETHER_API_KEY`
  - Sample models: `Qwen/Qwen3-Coder-480B-A35B-Instruct-FP8`, `meta-llama/Llama-3.3-70B-Instruct-Turbo`
- `fireworks:` (`fw:`) — Fireworks AI · env: `FIREWORKS_API_KEY`
  - Sample models: `accounts/fireworks/models/qwen3-coder-480b-a35b-instruct`, `accounts/fireworks/models/deepseek-r1`
- `opencode:` (`oc:`, `zen:`) — OpenCode Zen · env: `OPENCODE_API_KEY`
  - Sample models: `deepseek-v4-flash-free`, `nemotron-3-ultra-free`, `mimo-v2.5-free`, `big-pickle`
- `github:` (`ghmodels:`) — GitHub Models · env: `GITHUB_TOKEN`
  - Sample models: `openai/gpt-4.1`, `meta/llama-3.3-70b-instruct`
- `nvidia:` (`nim:`, `nv:`) — NVIDIA NIM · env: `NVIDIA_API_KEY`
  - Sample models: `nvidia/llama-3.3-nemotron-super-49b-v1`
- `nebius:` — Nebius Token Factory · env: `NEBIUS_API_KEY`
  - Sample models: `deepseek-ai/DeepSeek-R1`, `Qwen/Qwen3-Coder-480B-A35B-Instruct`
- `featherless:` — Featherless AI · env: `FEATHERLESS_API_KEY`
  - Sample models: `Qwen/Qwen3-Coder-30B-A3B-Instruct`
- `arcee:` — Arcee AI · env: `ARCEE_API_KEY`, `ARCEE_TOKEN`
  - Sample models: `virtuoso-large`, `coder-large`

### Private, European, ZDR & Crypto-Funded
- `hetzner:` (`htz:`) — Hetzner AI (EU) · env: `HETZNER_INFERENCE_TOKEN`, `HETZNER_API_KEY`
  - Sample models: `glm-5.3`, `qwen3-coder`
- `scaleway:` (`scw:`) — Scaleway (EU/ZDR) · env: `SCW_SECRET_KEY`, `SCALEWAY_API_KEY`
  - Sample models: `qwen3-coder-30b-a3b-instruct`, `llama-3.3-70b-instruct`
- `venice:` (`veniceai:`) — Venice.ai (ZDR) · env: `VENICE_API_KEY`
  - Sample models: `abliteration-abliterated-model-large-v2`, `z-ai-glm-5-3`, `z-ai-glm-5-3-flash`, `glm-5-3-flash-uncensored`
- `zai:` (`z.ai:`, `zhipu:`, `glm:`) — Z.ai (GLM) · env: `ZAI_API_KEY`, `ZHIPU_API_KEY`
  - Sample models: `glm-5.3`, `glm-5`, `glm-4.7`
- `chutes:` — Chutes (ZDR/TEE) · env: `CHUTES_API_KEY`
  - Sample models: `zai-org/GLM-5`, `deepseek-ai/DeepSeek-R1`
- `nanogpt:` (`nano-gpt:`) — NanoGPT (ZDR) · env: `NANOGPT_API_KEY`
  - Sample models: `zai-org/glm-5`, `deepseek/deepseek-r1`
- `tinfoil:` — Tinfoil (TEE) · env: `TINFOIL_API_KEY`
  - Sample models: `llama3-3-70b`, `deepseek-r1-0528`
- `phala:` (`redpill:`) — Phala / RedPill (TEE) · env: `PHALA_API_KEY`, `REDPILL_API_KEY`
  - Sample models: `deepseek/deepseek-r1`, `phala/gpt-oss-120b`
- `ppq:` (`payperq:`) — PayPerQ (Lightning/Crypto) · env: `PPQ_API_KEY`
  - Sample models: `claude-sonnet-4-5`, `gpt-5`, `deepseek-r1`
- `routstr:` — Routstr (Cashu eCash) · env: `ROUTSTR_API_KEY`
  - Sample models: `deepseek/deepseek-r1`, `anthropic/claude-sonnet-4`

### Local Models
- `ollama:` — Ollama local daemon · env: `OLLAMA_API_KEY` (optional)
  - Sample models: `qwen3-coder`, `llama3.3`, `deepseek-r1`, `gemma3`
- `lmstudio:` (`lms:`) — LM Studio local server · env: `LMSTUDIO_API_KEY` (optional)
  - Sample models: `local-model`
- `huggingface:` (`hf:`, `local:`) — Local GGUF / Hugging Face weights · env: `HF_TOKEN`
  - Sample models: `gemma`, `qwen3-8b`, `llama3.2`, `deepseek-r1`

### Enterprise Cloud
- `bedrock:` (`amazon-bedrock:`, `aws-bedrock:`) — Amazon Bedrock · env: `AWS_BEARER_TOKEN_BEDROCK`, `AWS_ACCESS_KEY_ID`
  - Sample models: `anthropic.claude-sonnet-4-20250514-v1:0`
- `vertex:` (`google-vertex:`) — Google Vertex AI · env: `VERTEX_API_KEY`, `GOOGLE_CLOUD_PROJECT`
  - Sample models: `claude-sonnet-4@20250514`, `gemini-2.5-pro`
- `azure:` (`azure-openai:`, `foundry:`) — Azure OpenAI / Foundry · env: `AZURE_OPENAI_API_KEY`, `AZURE_API_KEY`
  - Sample models: `gpt-4.1`, `gpt-5`, `o4-mini`
""",
    ),
    (
        "plugins",
        "Plugins & Skills",
        "Load Claude, OMP, and Pi plugins, SKILL.md files, and custom commands.",
        """# Plugins & Skills

Extend Kraut Code with reusable workflows, MCP servers, hooks, and `SKILL.md` instruction packs from Claude Code, OMP, or Pi (two other open coding harnesses).

## Discovery Paths
- `.claude/plugins/` in your repository
- `--plugin-dir <path>` or `--plugin-url <url>` passed at startup
- External `SKILL.md` directories (auto-detected): `~/.omp/skills/`, `~/.omp/plugins/*/skills/`, `~/.pi/skills/`, `.omp/skills/`, and `.pi/skills/`

## Plugin Directory Layout
```text
my-plugin/
  .claude-plugin/plugin.json   # or plugin.json
  commands/*.md                # custom slash commands
  skills/my-skill/SKILL.md     # reusable instructions
  .mcp.json                    # bundled MCP servers
  hooks/hooks.json             # bundled hooks
```

## Minimal `SKILL.md`
```markdown
---
name: release-check
description: Verify tests, changelog, and release checksums before tagging.
---

1. Check `git status` is clean.
2. Run the project test suite.
3. Verify checksums match the built artifacts.
```

## Managing Plugins
`kraut plugins` is an alias for `kraut plugin`:
```sh
kraut plugin list
kraut plugins marketplace list
```

Inside a session:
- `/plugin` — browse and manage installed plugins
- `/skills` — list detected skills
- `/reload-plugins` / `/reload-skills` — pick up changes without restarting
""",
    ),
    (
        "env-vars",
        "Environment Variables",
        "Environment variables controlling auth for all 32 providers, relays, search, updates, and cloud storage.",
        """# Environment Variables

Prefer storing API keys in your OS keyring with `kraut auth` or `/keys` rather than exporting them in shell profiles (see [API Key Management](/docs/api-keys)). Environment variables are handy for CI, relays, and one-off overrides.

## Auth & Providers (All 32 Built-In)
| Variable(s) | Provider (`prefix:`) |
| --- | --- |
| `KRAUT_API_KEY` / `ANTHROPIC_API_KEY` | Anthropic (`anthropic:`) |
| `OPENAI_API_KEY` | OpenAI (`openai:`) |
| `OPENROUTER_API_KEY` | OpenRouter (`openrouter:`) |
| `GEMINI_API_KEY` / `GOOGLE_API_KEY` | Google Gemini (`gemini:`) |
| `GROQ_API_KEY` | Groq (`groq:`) |
| `DEEPSEEK_API_KEY` | DeepSeek (`deepseek:`) |
| `MISTRAL_API_KEY` | Mistral AI (`mistral:`) |
| `XAI_API_KEY` | xAI (`xai:`) |
| `TOGETHER_API_KEY` | Together AI (`together:`) |
| `FIREWORKS_API_KEY` | Fireworks AI (`fireworks:`) |
| `OLLAMA_API_KEY` | Ollama local (`ollama:`) |
| `LMSTUDIO_API_KEY` / `LM_STUDIO_API_KEY` | LM Studio local (`lmstudio:`) |
| `HF_TOKEN` / `HUGGING_FACE_HUB_TOKEN` | HuggingFace local (`huggingface:`) |
| `VENICE_API_KEY` | Venice.ai ZDR (`venice:`) |
| `HETZNER_INFERENCE_TOKEN` / `HETZNER_API_KEY` | Hetzner AI EU (`hetzner:`) |
| `ZAI_API_KEY` / `ZHIPU_API_KEY` | Z.ai GLM (`zai:`) |
| `SCW_SECRET_KEY` / `SCALEWAY_API_KEY` | Scaleway EU/ZDR (`scaleway:`) |
| `NEBIUS_API_KEY` | Nebius Token Factory (`nebius:`) |
| `CHUTES_API_KEY` | Chutes ZDR/TEE (`chutes:`) |
| `NANOGPT_API_KEY` | NanoGPT ZDR (`nanogpt:`) |
| `PPQ_API_KEY` | PayPerQ Lightning/Crypto (`ppq:`) |
| `ROUTSTR_API_KEY` | Routstr Cashu eCash (`routstr:`) |
| `TINFOIL_API_KEY` | Tinfoil TEE (`tinfoil:`) |
| `PHALA_API_KEY` / `REDPILL_API_KEY` | Phala / RedPill TEE (`phala:`) |
| `FEATHERLESS_API_KEY` | Featherless AI (`featherless:`) |
| `ARCEE_API_KEY` / `ARCEE_TOKEN` | Arcee AI (`arcee:`) |
| `AWS_BEARER_TOKEN_BEDROCK` / `AWS_ACCESS_KEY_ID` (+ `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `AWS_REGION`) | Amazon Bedrock (`bedrock:`) |
| `VERTEX_API_KEY` / `GOOGLE_CLOUD_PROJECT` | Google Vertex AI (`vertex:`) |
| `OPENCODE_API_KEY` | OpenCode Zen (`opencode:`) |
| `GITHUB_TOKEN` | GitHub Models (`github:`) |
| `NVIDIA_API_KEY` | NVIDIA NIM / API Catalog (`nvidia:`) |
| `AZURE_OPENAI_API_KEY` / `AZURE_API_KEY` | Azure OpenAI / Foundry (`azure:`) |

## Search, Relays & Storage
| Variable | Purpose |
| --- | --- |
| `BRAVE_API_KEY` | Brave Search API key for WebSearch |
| `KRAUT_BRAVE_X402` | Enable x402 USDC pay-per-search micropayments |
| `KRAUT_CDP_URL` | Local Chrome DevTools endpoint (default `http://127.0.0.1:9222`) |
| `KRAUT_IROH_RELAY` | `off` (LAN only, default), `default`, `azlin`, or custom `https://` relay URL |
| `AZLIN_S3_ENDPOINT` / `AZLIN_S3_BUCKET` | S3-compatible endpoint and bucket for `kraut archive --azlin` |

## Updates & Display
| Variable | Purpose |
| --- | --- |
| `DISABLE_AUTOUPDATER=1` / `KRAUT_NO_AUTO_UPDATE=1` / `CLAUDE_CODE_DISABLE_AUTO_UPDATE=1` | Disable background release checks |
| `KRAUT_NO_GUI=1` | Fetch the CLI-only binary when running `install.sh` |
| `NO_COLOR=1` | Disable ANSI colors in CLI output |
""",
    ),
    (
        "keybindings",
        "Keybindings",
        "Keyboard shortcuts for transcript scrolling, editing, dialogs, and mode switching.",
        """# Keybindings

These shortcuts work across Kraut Code's interactive TUI. Most dialogs and pickers also support mouse clicks and hover highlighting.

## Session & Mode Controls
- `Shift+Tab` — cycle permission mode (`manual` → `acceptEdits` → `plan` → `auto` → `dontAsk` → `bypassPermissions`)
- `Ctrl+P` — open the `/sandbox` permissions dialog
- `Ctrl+O` — toggle expanded tool output / view
- `Ctrl+T` — toggle thinking / task display
- `Ctrl+L` — redraw and clear screen chrome
- `Ctrl+C` — clear input or interrupt active work (double press to exit)
- `Ctrl+D` — exit when the input box is empty
- `Esc` — close the active modal or cancel a live preview
- `/` — open the slash-command palette (at the start of the prompt)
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
        "TUI Mode",
        "Prompt box, tool output cards, slash palette, overlays, and background jobs in the terminal.",
        """# TUI Mode

Running `kraut` with no prompt opens the interactive terminal interface built with `ratatui`. Most controls, dialogs, and expandable rows work with both keyboard shortcuts (see [Keybindings](/docs/keybindings)) and mouse clicks.

## Main Screen & Pinned Prompt Box
<!-- insert:placeholder -->

The conversation transcript scrolls independently while the prompt box stays pinned at the bottom so you can type your next message while output streams. The status line underneath shows the active permission mode, sandbox state, and any running background shells or subagents.

## Tool Output & Expandable Summaries
<!-- insert:placeholder -->

Each tool call appears inline with a compact status line. Click a summary row (or toggle with `Ctrl+O`) to expand or collapse detailed outputs and diffs without losing your place in the transcript.

## Slash-Command Palette & Pickers
<!-- insert:placeholder -->

Type `/` at the start of the prompt to open the fuzzy command palette. Commands like `/model`, `/effort`, `/theme`, and `/output-style` open compact bottom-anchored pickers with hover highlighting.

## Sandbox Overlay & API Error Recovery
<!-- insert:placeholder -->

Press `Ctrl+P` (or run `/sandbox`) to inspect and adjust allowed filesystem paths, visible environment variables, and network access. If a provider returns `401`, `402`, or `429`, a recovery dialog opens where you can paste a new key straight into the OS keyring or switch providers.

## Background Jobs & Subagents
<!-- insert:placeholder -->

When background shells or subagents are active, press `Down` on an empty prompt (or click the status bar hint) to open the manager overlay where you can inspect status, pause, or stop running tasks.
""",
    ),
    (
        "gui-mode",
        "GUI Mode",
        "Dual-sidebar desktop workspace rendered on CPU with Chat, Session Preview, Subagents, Tasks, and Archive views.",
        """# GUI Mode

Run `kraut gui` to launch the native desktop workspace built with the static Azul CPU UI toolkit — no GPU driver required. Heavy tasks such as session discovery, file parsing, streaming chat, and zip archiving all run off the main thread so the window stays responsive.

## Chat View (Default)
<!-- insert:placeholder -->

The dual sidebar lists your saved conversations alongside navigation views. The default **Chat** view pairs a model picker dropdown with a multi-line composer and live Markdown streaming.

## Session Preview
<!-- insert:placeholder -->

Selecting a saved conversation opens a formatted Markdown preview instead of a raw log dump, including cached rendering for embedded base64 images.

## Subagents
<!-- insert:placeholder -->

Monitor every spawned subagent with live running and total counts, inspect their status, and pause or stop agents that hit limits or stall. You can cap concurrency via `maxConcurrentSubagents` in settings.

## Tasks & Watchers
<!-- insert:placeholder -->

Shows active background threads and timers driving directory scans, streaming responses, and scheduled jobs inside the desktop app.

## Storage & Archive
<!-- insert:placeholder -->

Review local session storage by size and age, pick a date range (oldest first), and run a **dry run with confirmation** before backing up sessions to a local `.zip` or S3-compatible bucket with live progress updates.

## Mobile Pairing & Voice Dictation
<!-- insert:placeholder -->

Use the toolbar buttons to open **Pair Mobile (LAN)** (peer-to-peer QR pairing, see [Remote Control & QR Pairing](/docs/remote-control)) or **Dictate (Voice)** for push-to-talk input directly in the desktop window.
""",
    ),
    (
        "output-styles",
        "Output Styles",
        "Switch between default, concise, explanatory, and learning response styles.",
        """# Output Styles

Control how verbose and structured Kraut Code's responses are. Running `/output-style` with no arguments opens an interactive picker modal; passing a name switches immediately and saves `"outputStyle"` in `~/.kraut/settings.json`.

## Available Styles
- `/output-style default` — balanced explanations and code changes for everyday work
- `/output-style concise` — short, direct answers with minimal commentary
- `/output-style explanatory` — extra context explaining tradeoffs and why changes were made
- `/output-style learning` — step-by-step walkthroughs designed for exploring unfamiliar codebases

## Persisting a Default
You can also set the style directly in `~/.kraut/settings.json` or `.kraut/settings.json`:
```json
{
  "outputStyle": "concise"
}
```
""",
    ),
    (
        "security",
        "Security & Privacy",
        "How Kraut Code protects your keys, files, shell commands, and privacy — local-first with zero telemetry.",
        """# Security & Privacy

Kraut Code is built to keep your machine, credentials, and conversations private and contained by default.

## Security Protections
- Written in safe Rust with strict compiler checks against memory errors and accidental crashes.
- API keys live in your OS keyring (Keychain / Credential Manager / Secret Service) — never printed or saved to logs. See [API Key Management](/docs/api-keys).
- Shell commands can be isolated with macOS Seatbelt or Linux Bubblewrap, with API keys and tokens scrubbed from child shells. See [Sandboxing & Search](/docs/sandboxing).
- Downloads are verified with SHA-384 checksums and optional post-quantum signatures before replacing your binary. See [Updates & Verification](/docs/updates-and-signing).

## Local-First Privacy
Kraut Code sends no telemetry or fingerprinting back to us.
- **Session transcripts**: stored locally as JSONL files so you can search, resume, or archive them anytime.
- **Usage ledger**: local token and spend tracking at `~/.kraut/usage.jsonl`.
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

<!-- insert:placeholder -->

## What You Can Do From the Dialog
- **Paste a new API key**: Kraut auto-detects the provider from common prefixes (such as `sk-ant-...`, `sk-or-...`, or `AIza...`) and saves it straight to your OS keyring.
- **Switch model or provider**: jump directly to another configured provider or local model.
- **Inspect usage and limits**: view session cost, tokens, and quota status.
- **Manage keys (`/keys`)**: spot stale, duplicate, or plaintext keys on disk and clean them up.
""",
    ),
    (
        "amazon-bedrock",
        "Amazon Bedrock",
        "Use Amazon Bedrock natively with bearer tokens, AWS SigV4, or a custom proxy.",
        """# Amazon Bedrock

Kraut Code supports Amazon Bedrock natively via the `bedrock:` prefix (aliases: `amazon-bedrock:`, `aws-bedrock:`).

## Authentication Options
1. **Bearer token**: store `AWS_BEARER_TOKEN_BEDROCK` in your OS keyring or environment.
2. **Native AWS SigV4**: set `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` (plus optional `AWS_SESSION_TOKEN` and `AWS_REGION` / `AWS_DEFAULT_REGION`, default `us-east-1`).
3. **Custom OpenAI-compatible proxy**: configure `baseUrl` in `~/.kraut/providers.json` if routing through LiteLLM or an internal gateway.

## Usage
```sh
AWS_REGION=us-east-1 kraut --model bedrock:anthropic.claude-sonnet-4-20250514-v1:0
```

## Optional Proxy Config (`~/.kraut/providers.json`)
```json
{
  "bedrock": {
    "baseUrl": "https://your-bedrock-proxy.example/v1",
    "apiKeyEnv": "AWS_BEARER_TOKEN_BEDROCK"
  }
}
```
""",
    ),
    (
        "google-vertex-ai",
        "Google Vertex AI",
        "Use Google Vertex AI models through an OpenAI-compatible gateway in Kraut Code.",
        """# Google Vertex AI

Kraut Code recognizes the `vertex:` prefix (alias: `google-vertex:`) along with `VERTEX_API_KEY` and `GOOGLE_CLOUD_PROJECT`.

## Configuring a Gateway
Vertex AI currently routes through any OpenAI-compatible endpoint you set in `~/.kraut/providers.json`:

```json
{
  "vertex": {
    "baseUrl": "https://your-vertex-proxy.example/v1",
    "apiKeyEnv": "VERTEX_API_KEY"
  }
}
```

## Usage
```sh
kraut --model vertex:claude-sonnet-4@20250514
kraut --model vertex:gemini-2.5-pro
```
""",
    ),
    (
        "microsoft-foundry",
        "Azure OpenAI / Foundry",
        "Configure Azure OpenAI and Microsoft Foundry deployments in Kraut Code.",
        """# Azure OpenAI / Foundry

Kraut Code supports Azure OpenAI and Microsoft Foundry with the `azure:` prefix (aliases: `azure-openai:`, `foundry:`).

## Configuration
Set your deployment `baseUrl` in `~/.kraut/providers.json` and store your key in the OS keyring (or `AZURE_OPENAI_API_KEY` / `AZURE_API_KEY`):

```json
{
  "azure": {
    "baseUrl": "https://your-resource.openai.azure.com/openai/deployments/your-deployment"
  }
}
```

## Usage
```sh
kraut --model azure:gpt-5
```
""",
    ),
    (
        "self-hosted-environments",
        "Self-Hosted Cloud Integration",
        "Connect external self-hosted services for publishing, CI offloading, backups, and NAT relays.",
        """# Self-Hosted Cloud Integration

Kraut Code works completely locally by default. A few commands — publishing sites, offloading CI jobs, backing up encrypted session archives, or pairing across networks — can optionally connect to self-hosted services that you run on your own servers.

## Setting Up Your Own Services
Install the two companion services on any Linux VPS (or your own home server) using their built-in installers:

- **Reverse proxy & site hosting (`azproxy`)** — serves sites and release artifacts deployed with `kraut ship`. Docs: [proxy.azlin.io](https://proxy.azlin.io)
  ```sh
  azproxy install --mode system
  ```
- **CI runner mesh (`azci`)** — runs workflows dispatched with `/ci` on your own build servers instead of GitHub Actions. Docs: [ci.azlin.io](https://ci.azlin.io)
  ```sh
  azci install
  ```

## Connecting Kraut Code
- **Publish sites & artifacts (`kraut ship`)**: deploys a build folder to your `azproxy` mesh with secret scanning and signed bundles.
  ```sh
  kraut ship ./dist --site app.example.org --network prod
  kraut ship ./dist --site app.example.org --network prod --percent 0 --acme --dry-run
  ```
- **Encrypted archive backups (`kraut archive --azlin`)**: uploads session `.zip` archives to any S3-compatible bucket (`AZLIN_S3_ENDPOINT`, `AZLIN_S3_BUCKET`).
  ```sh
  kraut archive --azlin --azlin-bucket my-drive-bucket
  ```
- **Cross-network relay (`KRAUT_IROH_RELAY`)**: set `off` (default, local network only), `default`, `azlin`, or your own `https://` relay URL for the initial NAT handshake.
- **Self-hosted model servers**: point Kraut at Ollama (`ollama:...`), Hetzner (`hetzner:...`), or any OpenAI-compatible URL in `~/.kraut/providers.json`.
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
    ("Start", ["setup", "interactive-mode", "cli-reference", "commands", "keybindings", "gui-mode"]),
    ("Daily Coding", ["model-config", "output-styles", "memory", "hooks", "mcp", "plugins"]),
    ("Models & Spend", ["api-keys", "costs", "errors", "amazon-bedrock", "google-vertex-ai", "microsoft-foundry"]),
    ("Security & Storage", ["permissions", "permission-modes", "sandboxing", "security", "sessions-and-archive"]),
    ("Desktop & Self-Hosted", ["remote-control", "self-hosted-environments", "updates-and-signing", "settings", "env-vars"]),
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
        if re.match(r"^<!--\s*insert:placeholder\s*-->$", s):
            close_blocks()
            out.append('<div class="shot-placeholder" aria-hidden="true"></div>')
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
      <button class="fl-orb fl-orb-menu" type="button" aria-label="Open navigation menu" aria-expanded="false" aria-controls="site-nav-panel">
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
          <li><a href="/docs/setup">Installation</a></li>
          <li><a href="/docs/api-keys">API Key Management</a></li>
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
            f'<div class="shot-placeholder" aria-hidden="true"></div>'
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
    redirect_dir = SITE_DOCS / "providers"
    redirect_dir.mkdir(parents=True, exist_ok=True)
    (redirect_dir / "index.html").write_text(
        '<!doctype html><html lang="en"><head><meta charset="utf-8" />'
        '<meta http-equiv="refresh" content="0; url=/docs/api-keys/" />'
        '<link rel="canonical" href="/docs/api-keys/" />'
        '<title>API Key Management — Kraut Code Docs</title></head>'
        '<body><p>Moved to <a href="/docs/api-keys/">API Key Management</a>. '
        'For the full provider list, see <a href="/docs/model-config/">Model Configuration</a>.</p>'
        '</body></html>',
        encoding="utf-8",
    )
    du_dir = SITE_DOCS / "data-usage"
    du_dir.mkdir(parents=True, exist_ok=True)
    (du_dir / "index.html").write_text(
        '<!doctype html><html lang="en"><head><meta charset="utf-8" />'
        '<meta http-equiv="refresh" content="0; url=/docs/security/" />'
        '<link rel="canonical" href="/docs/security/" />'
        '<title>Security &amp; Privacy — Kraut Code Docs</title></head>'
        '<body><p>Moved to <a href="/docs/security/">Security &amp; Privacy</a>.</p>'
        '</body></html>',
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
