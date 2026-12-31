# Usage, Spend Tracking & Cost Control

Every completed turn is recorded locally in `~/.kraut/usage.jsonl` with token counts, cache hits, provider, model, and estimated USD cost. Nothing is uploaded anywhere.

## Inspecting Spend

<!-- insert:screenshot:usage -->

- **`/overview`**: combined snapshot of your active sessions, spend, and archive health.
- **`/usage`** (aliases `/cost`, `/stats`): scrollable modal showing:
  - Current session tokens, cache read/write, cost, and context usage
  - Totals for **Today**, **Last 7 days**, **This month**, and **All-time**
  - A proportional cost-share bar colored by provider
  - **By Provider** and **By Model** breakdowns
- **`kraut usage`**: prints the same summary in your terminal (honors `NO_COLOR=1`).
- **`kraut usage --json`**: machine-readable JSON for scripts.

## Retro Cost Analysis

<!-- insert:screenshot:usage-retro -->

```sh
kraut usage --retro
```

Scans your local session history, groups tasks by complexity (never downgrading code review or security tasks), suggests cheaper models that match each tier, and writes `~/.kraut/routing-profile.json` for `--model auto`.

## Caching & Token Savings

- **Read deduplication** skips re-sending unchanged files that were already read in the session.
- **Extended prompt caching** supports `ttl: "1h"` on Anthropic models for long pauses between turns.
- **Live pricing cache** refreshes model rates from `models.dev` into `~/.kraut/pricing-cache.json`.
