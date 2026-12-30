# Kraut Code (`kraut`)

> A fast, single-binary **Claude Code** CLI clone written in Rust with [`ratatui`](https://ratatui.rs), designed so your existing Claude settings, flags, hooks, MCP configs, and JSONL sessions carry straight over.

Website: **https://krautcode.app**

## Workspace Layout

- `crates/kraut-config` — Claude-compatible `settings.json` loader (merges `~/.claude`, `~/.kraut`, `.claude`, `.kraut`, `settings.local.json`, and `--settings`), unknown-key preservation, MCP config loader, `CLAUDE.md`/`KRAUT.md` discovery, and API key resolution (`KRAUT_API_KEY`, `ANTHROPIC_API_KEY`, `~/.config/kraut/key`, `~/.config/mini-cc/key`, `apiKeyHelper`).
- `crates/kraut-core` — Streaming Anthropic Messages API client (`reqwest` + `rustls`), extended thinking budget mapped from `--effort`, fallback models, budget cap, tool registry (`Read`, `Write`, `Edit` with unified diffs, `Bash`, gitignore-aware `Glob` & `Grep`), permission rule engine (`Bash(git *)`, etc.), `PreToolUse`/`PostToolUse` hook runner, and `~/.claude/projects/` JSONL session persistence.
- `crates/kraut-cli` — The `kraut` binary: Claude Code 2.1.358-compatible `clap` CLI, interactive `ratatui` TUI (with permission modals, diffs, slash commands, screen-reader mode), headless `-p/--print` (`text`, `json`, `stream-json`), and subcommands (`doctor`, `auth`, `config`, `mcp`, `sessions`, `agents`, `purge`, `update`).
- `site/` — Static website for `https://krautcode.app` with `CNAME`, `install.sh`, and preview UI.
- `.github/workflows/` — Cross-platform CI (`ci.yml`), multi-target release build & GitHub Pages deployment (`release.yml`), and live site watchdog (`post-release.yml`, inspired by `azul`).

## Building

```bash
cargo build --release --bin kraut
cargo test --workspace
```

## Quick Start

```bash
export ANTHROPIC_API_KEY=sk-ant-...
# or place your key in ~/.config/kraut/key (or reuse ~/.config/mini-cc/key)

kraut doctor          # inspect merged settings, auth, MCP servers, sessions
kraut                 # launch interactive ratatui TUI
kraut -p "explain this repo" --output-format stream-json
```

## DNS Setup for `krautcode.app`

In GitHub repository **Settings → Pages**:
1. Source: **GitHub Actions**
2. Custom domain: `krautcode.app`
3. Point `krautcode.app` `A` records to GitHub Pages IPs (`185.199.108.153`–`111.153`) and/or `www` `CNAME` to `fschutt.github.io`.

## License

MIT
