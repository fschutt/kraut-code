# Kraut Code

[![Release](https://img.shields.io/github/v/release/fschutt/kraut-code?style=flat-square&color=eb7226)](https://github.com/fschutt/kraut-code/releases) [![CI](https://img.shields.io/github/actions/workflow/status/fschutt/kraut-code/ci.yml?branch=main&style=flat-square)](https://github.com/fschutt/kraut-code/actions) [![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](./LICENSE)

Kraut Code (`kraut`) is a single-binary agentic coding tool written in Rust with [`ratatui`](https://ratatui.rs) that lives in your terminal, understands your codebase, and keeps compatibility with Claude Code settings, flags, hooks, MCP configs, and JSONL sessions -- with OpenCode-style multi-provider support (27 built-in providers including local/EU/ZDR/TEE hosts) and OS keyring API key management.

**Learn more at [krautcode.app](https://krautcode.app)**.

## Get started

For prebuilt binaries and release notes, see [GitHub Releases](https://github.com/fschutt/kraut-code/releases).

1. Install Kraut Code:

    **macOS / Linux (Recommended):**
    ```bash
    curl -fsSL https://krautcode.app/install.sh | sh
    ```

    **Windows:**
    Download `kraut-x86_64-pc-windows-msvc.zip` from [GitHub Releases](https://github.com/fschutt/kraut-code/releases/latest).

    **From source (Cargo):**
    ```bash
    cargo install --git https://github.com/fschutt/kraut-code kraut-cli
    ```

2. Store an API key securely in your OS keyring (provider is auto-detected from the key prefix, e.g. `sk-ant-`, `sk-or-`, `AIza`, `gsk_`, `hf_`):
    ```bash
    kraut auth login --key <YOUR_KEY>
    ```
    Or run a local model with zero API keys (e.g. `kraut --model ollama:qwen3-coder` or `kraut --model hf:gemma --auto-install`).

3. Navigate to your project directory and run `kraut`.

    Common commands:
    ```bash
    kraut                                     # interactive TUI
    kraut -p "explain this repo"              # headless print mode
    kraut -p "hi" --output-format stream-json # streaming NDJSON output
    kraut providers                           # list all 27 built-in providers
    kraut usage --retro                       # monthly spend & JSONL cost retro
    kraut archive --list                      # inspect session disk usage
    kraut backup --pick --dry-run             # private GitHub/GitLab session backup
    kraut auth scan                           # check keyring, stale & loose keys
    kraut doctor                              # inspect settings, auth, MCP & sessions
    ```

## Plugins

Kraut Code loads Claude Code-compatible plugins via `--plugin-dir <path>` and `--plugin-url <url>` (`.zip` or directory), including custom slash commands, skills, agents, and MCP servers. Use `/plugin` or `kraut plugin list` to inspect loaded plugins.

## Reporting Bugs

We welcome your feedback and bug reports. File a [GitHub issue](https://github.com/fschutt/kraut-code/issues).

## Data collection, usage, and retention

Kraut Code collects **no telemetry**.

### How your data is handled

- **Sessions & usage** stay local on your machine (`~/.claude/projects/` and `~/.kraut/usage.jsonl`).
- **API keys** are stored in your OS keyring (macOS Keychain, Windows Credential Manager, Linux Secret Service). Metadata in `~/.kraut/key-index.json` stores only masked previews, fingerprints, and `active`/`stale` status — never raw secrets.
- **Model requests** are sent directly to whichever provider you configure (Anthropic, OpenAI, OpenRouter, Gemini, Venice, Hetzner, Z.ai, Tinfoil, Ollama, local HuggingFace/Unsloth, etc.).

### Privacy safeguards

- `kraut auth scan` detects loose plaintext keys in environment variables or legacy keyfiles and flags prefix/provider mismatches.
- `kraut backup --delete-local` only deletes a local session after verifying that the remote push HEAD matches the local HEAD in a **private** repository.
- Use `kraut archive --list` and `kraut usage --retro` to inspect local disk usage and cost savings opportunities entirely offline.

## License

MIT
