# Getting Started

Kraut Code (`kraut`) is a single-binary Rust coding agent compatible with Claude Code settings, hooks, `CLAUDE.md`, MCP configs, OMP/Pi skills, and JSONL sessions.

## Install

```sh
curl -fsSL https://krautcode.app/install.sh | sh
```

On macOS ARM64 and Linux x86_64, `install.sh` downloads the unified binary (CLI + static CPU-only Azul GUI), verifies its **SHA-384** checksum sidecar (matching `tools.azlin.io` / `azci`), and swaps atomically into `~/.local/bin/kraut`.

Set `KRAUT_NO_GUI=1` to install the CLI-only binary.

## First Run

```sh
# Interactive TUI (prompts for folder trust first)
kraut

# Single-shot non-interactive prompt
kraut -p "summarize this repository"

# Resume the previous session
kraut --continue
kraut --resume <session-id>

# Launch the static CPU session & archive GUI
kraut gui
```

## Essential Slash Commands

- `/help` — Slash commands, keybindings, CLI flags, providers, and these Docs
- `/model` — Switch between any of the 32 built-in providers or local models
- `/keys` — Manage API keys in the OS keyring and audit plaintext leaks
- `/usage` — Color-coded spend breakdown by provider and model
- `/archive` — Inspect disk space and zip/clean up old AI sessions
- `/sandbox` — Toggle macOS Seatbelt / Linux Bubblewrap isolation
- `/btw` — Ask a quick side question without polluting the main transcript
- `/about` — Version, Our Lady Braille portrait, live binary **SHA-384**, and PQC signing status
