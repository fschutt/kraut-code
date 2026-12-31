# Web Search, Payments & Sandboxing

## WebSearch & Agentic Payments (`/search`)

<!-- insert:screenshot:search-payments -->

Kraut Code supports four search backends in priority order (configurable via `/search`):

1. **Brave Search API** (using `BRAVE_API_KEY` from the OS keyring)
2. **Brave x402 HTTP 402 flow** (auto-signs via `KRAUT_X402_SIGNER` / `purl` when within budget)
3. **Local Chrome CDP** (drives a live tab when `127.0.0.1:9222` is open)
4. **DuckDuckGo HTML fallback** (zero API key required)

### Spend Cap Ledger

x402 micropayments use a 6-decimal integer micro-USD ledger persisted at `~/.kraut/x402-budget.json` (default: **$5.00/month UTC**, **$0.05/query**). Inspect or update via `kraut auth x402-budget`.

## OS Sandboxing (`/sandbox`)

<!-- insert:screenshot:sandbox -->

Shell commands executed by the agent can be isolated with pure-safe OS primitives:

- **macOS**: `sandbox-exec` Seatbelt profile hiding sensitive credential paths
- **Linux**: Bubblewrap (`bwrap`) with `--cap-drop ALL`
- **Secret scrubbing**: removes API keys and token env vars from child shells

Modes:

- `/sandbox off` — Disabled
- `/sandbox auto` — Default adaptive sandboxing
- `/sandbox strict` — Maximum isolation (default when launched with `--restricted`)

Inspect active backend and rules anytime with `/sandbox`.
