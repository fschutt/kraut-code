# Web Search, Payments, RAG & Sandboxing

## Layered Search & Custom RAG (`/search`)

<!-- insert:screenshot:search-payments -->

Kraut Code can layer search backends in priority order — configure them anytime with `/search`:

1. **Brave Search API** (using `BRAVE_API_KEY` from your OS keyring)
2. **Brave x402 pay-per-search** (USDC micropayments signed automatically when within your budget)
3. **Local Chrome session** (uses a live tab when Chrome DevTools is open on `127.0.0.1:9222`)
4. **DuckDuckGo fallback** (no API key required)
5. **Custom RAG adapters** — attach local directories, CLI tools, or HTTP JSON endpoints directly to your agent sandbox so search queries include your own docs and knowledge base.

### Spend Cap Ledger

x402 micropayments are capped with a local budget stored at `~/.kraut/x402-budget.json` (default: **$5.00/month UTC**, **$0.05/query**). View or update limits with `kraut auth x402-budget`.

## Local Sandbox & CI Dispatch (`/sandbox`, `/run`, `/ci`)

<!-- insert:screenshot:sandbox -->

Shell commands run inside OS-level isolation so an agent cannot wander outside your project or read your secrets:

- **macOS**: Seatbelt (`sandbox-exec`) hides sensitive credential directories
- **Linux**: Bubblewrap (`bwrap`) runs with dropped capabilities
- **Secret scrubbing**: strips API keys and token environment variables from child shells

Modes (toggle with `/sandbox` or `Ctrl+P`):

- `/sandbox off` — Disabled
- `/sandbox auto` — Default adaptive sandboxing
- `/sandbox strict` — Maximum isolation (also used by `--restricted`)

Use `/run <cmd>` to spin up a quick overlay command inside the sandbox, and `/ci` to dispatch workflows to your own CI network instead of GitHub Actions.
