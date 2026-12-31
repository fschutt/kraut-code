# Sessions, Forking & Archive Hub

Kraut Code stores sessions in Claude Code-compatible JSONL files and can unify, preview, compress, and archive sessions across **all** local AI coding tools:

- **Claude Code / Kraut** (`~/.claude/projects/`)
- **Antigravity** (`~/.gemini/antigravity/brain/`)
- **Gemini CLI** (`~/.gemini/tmp/`)
- **Codex** (`~/.codex/sessions/`)
- **OpenCode** (`~/.local/share/opencode/` — `opencode.db` + `-wal`/`-shm`, `worktree/`, `snapshot/`, `shell/`, `log/`, plus Desktop `drafts.sqlite` and legacy `storage/session/`)
- **Kimi** (`~/.kimi/sessions/`, `~/.local/share/kimi/sessions/`, and `kimi-desktop/` excluding auth stores and runtime bundles)

Every source gets a consistent **color badge** in both the `kraut gui` sidebar and TUI `/archive` modal so merged `All` views stay readable at a glance.

## Session Commands

- `/resume` — Pick and resume past sessions (shows custom titles)
- `/rename <title>` — Save a custom title in `<id>.meta.json`
- `/fork` / `/branch` — Clone the current conversation into a new branch
- `/export` — Export the session transcript to Markdown
- `/rewind` — Restore a turn/file checkpoint
- `/recap` — Summarize the current session

## Archiving & Base64 Image Deduplication

<!-- insert:screenshot:archive -->

<!-- insert:screenshot:archive-modal -->

<!-- insert:screenshot:gui-chat -->

- Run `/archive` inside the TUI, `kraut archive` in the CLI, or `kraut gui` for the static CPU desktop hub.
- Inline base64 images inside `.jsonl` transcripts are decoded once, deduplicated by content hash into `media/<hash>.<ext>`, and stored uncompressed inside the `.zip`.
- If `gh` or `glab` is authenticated, `kraut gui` offers **Backup → Private Repo Dry Run** with an oldest-first preview, date range picker, progress bar, and explicit confirmation before deleting locally.
