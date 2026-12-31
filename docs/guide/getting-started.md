# Getting Started

Kraut Code (`kraut`) is a single-binary coding agent that works as a drop-in replacement for Claude Code — reading your existing settings, hooks, `CLAUDE.md`, MCP configs, Pi/OMP plugins, and JSONL sessions — while adding sandboxing, 32 providers, session archiving, document I/O, and a fast desktop GUI.

## Install

```sh
curl -fsSL https://krautcode.app/install.sh | sh
```

On macOS ARM64 and Linux x86_64, `install.sh` downloads the unified binary (terminal TUI + desktop GUI), verifies its SHA-384 checksum, and installs it into `~/.local/bin/kraut`.

Set `KRAUT_NO_GUI=1` to install the smaller CLI-only binary.

## First Run

```sh
# Interactive TUI (asks before trusting a new folder)
kraut

# Run a single prompt and exit
kraut -p "summarize this repository"

# Pick up where you left off
kraut --continue
kraut --resume <session-id>

# Open the desktop GUI
kraut gui
```

## What Makes Kraut Different

1. **Full Claude CLI compatibility** — use your existing flags, settings, hooks, and publish workflows including artifacts, docs, and `kraut ship`.
2. **Local sandbox & CI dispatch** — run commands inside an overlay with `/run <cmd>`, configure permissions with `/sandbox` (`Ctrl+P`), and dispatch `/ci` to your own runner.
3. **Pi & OMP plugin support** — MCP servers and skills from Pi and OMP are auto-detected alongside your Claude configs.
4. **Session archive & cost control** — zip old sessions instead of deleting them, inspect spend and archive health with `/overview`, and fine-tune routing with a local decision model.
5. **Branch freely & freeze subagents** — `/btw` supports quick-branching without cluttering your main thread; `/freeze` suspends active subagents and `/resume` picks them back up.
6. **Layered search & RAG** — combine Brave Search, pay-per-search x402 USDC micropayments, your local Chrome session, DuckDuckGo fallback, and custom RAG adapters.
7. **Built-in document I/O** — read and write `docx`, `xlsx`, `html`, and `pdf` natively, and move files in and out of the sandbox with `/import <path>` and `/export`.

## Essential Slash Commands

- `/help` — Slash commands, keybindings, flags, providers, and offline docs
- `/model` — Switch between 32 built-in providers or local models
- `/keys` — Save API keys in your OS keyring and spot leaked plaintext keys
- `/overview` — Inspect sessions, spend, and archive health in one view
- `/usage` — Color-coded spend breakdown by provider and model
- `/archive` — Browse disk usage and zip/clean up old AI sessions
- `/sandbox` — Toggle isolation and permission rules (`Ctrl+P`)
- `/btw` — Ask a side question or branch off quickly
- `/freeze` / `/resume` — Pause active subagents and pick them back up later
- `/import` / `/export` — Move files and documents into or out of the sandbox
- `/about` — Version, checksum of the running binary, and signing status
