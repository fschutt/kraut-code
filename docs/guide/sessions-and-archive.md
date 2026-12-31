# Sessions, Branching & Archive Hub

Kraut Code saves sessions in Claude Code-compatible JSONL files and can browse, preview, compress, and archive sessions across all your local AI coding tools:

- **Claude Code / Kraut** (`~/.claude/projects/`)
- **Antigravity** (`~/.gemini/antigravity/brain/`)
- **Gemini CLI** (`~/.gemini/tmp/`)
- **Codex** (`~/.codex/sessions/`)
- **OpenCode** (`~/.local/share/opencode/`, desktop drafts, and legacy session storage)
- **Kimi** (`~/.kimi/sessions/`, `~/.local/share/kimi/sessions/`, and desktop sessions)

Each tool gets a distinct color badge in the `kraut gui` sidebar and TUI `/archive` modal so merged views stay easy to scan.

## Branching, Freezing & Session Commands

- `/btw` — Ask a quick side question or branch off into a new thread without polluting your main history
- `/fork` / `/branch` — Clone the current conversation to try another approach
- `/freeze` — Immediately pause and suspend running subagents
- `/resume` — Resume past sessions (with custom titles) or unfreeze suspended subagents
- `/overview` — Inspect active sessions, spend, and archive health at a glance
- `/rename <title>` — Give a session a custom title
- `/import <path>` / `/export` — Bring files into the sandbox or export your transcript and documents
- `/rewind` — Jump back to an earlier turn or file checkpoint
- `/recap` — Summarize the current session

## Archiving & Base64 Image Deduplication

<!-- insert:screenshot:archive -->

<!-- insert:screenshot:archive-modal -->

<!-- insert:screenshot:gui-chat -->

- Open `/archive` in the TUI, run `kraut archive` in the CLI, or launch `kraut gui` for the desktop hub.
- Old transcripts can be zipped instead of deleted — ready to revisit or use later when fine-tuning a local decision model for your workflow.
- Repeated inline base64 images inside `.jsonl` files are extracted once, deduplicated by hash into `media/<hash>.<ext>`, and stored uncompressed inside the `.zip`.
- If `gh` or `glab` is signed in, `kraut gui` also offers a private-repo backup dry run with oldest-first preview, date range picker, and confirmation before deleting anything locally.
