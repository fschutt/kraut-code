# Usage, Pricing & Retro Analysis

Every completed turn is logged locally in `~/.kraut/usage.jsonl` with input, output, cache read/write tokens, provider, model, and estimated USD cost.

## Color-Coded Views

<!-- insert:screenshot:usage -->

- **`/usage`** (aliases `/cost`, `/stats`): opens the scrollable Usage & Cost modal showing:
  - Current session tokens, cache read/write, cost, and context percentage
  - Local spend across **Today**, **Last 7 days**, **This month**, and **All-time**
  - A proportional **stacked cost-share bar** with a distinct color per provider
  - **By Provider** and **By Model** tables tinted by each owning provider's color
- **`kraut usage`**: prints the same color-coded bar and tables on TTYs (respecting `NO_COLOR=1`).
- **`kraut usage --json`**: outputs machine-readable JSON totals.

## Deterministic Retro Cost Analysis

<!-- insert:screenshot:usage-retro -->

```sh
kraut usage --retro
```

Scans local JSONL sessions, classifies task complexity (preserving a hard safety floor so security/review tasks are never downgraded), identifies cheaper models that match the intelligence tier, and saves `~/.kraut/routing-profile.json` for `--model auto`.

## Caching & Deduplication

- **Read deduplication** avoids re-sending unchanged file contents when read twice with no edits between.
- **Extended Anthropic prompt caching** supports `ttl: "1h"` for long idle sessions.
- **Pricing cache** refreshes live rates from `models.dev` into `~/.kraut/pricing-cache.json`.
