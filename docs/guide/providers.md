# Providers, Keyring & Auto-Routing

Kraut Code connects to **32 built-in providers** plus local models via short prefixes:

| Prefix | Provider | Notes |
|---|---|---|
| `ant:` | Anthropic | Claude Opus / Sonnet / Haiku (supports 1h prompt caching) |
| `oai:` | OpenAI | GPT-5 / o-series / Codex |
| `google:` | Google AI Studio | Gemini API (free tier available) |
| `or:` | OpenRouter | Single endpoint including `:free` routes |
| `groq:` | Groq | Fast inference with generous free tier |
| `opencode:` | OpenCode Zen | Free/subscription routes |
| `github:` | GitHub Models | Prototyping via GitHub token |
| `nvidia:` | NVIDIA NIM | API catalog |
| `venice:` | Venice AI | Private / abliterated models & Web3 key minting |
| `hetzner:` | Hetzner | Self-hosted GLM / OpenAI-compatible endpoints |
| `zai:` | Z.AI | GLM models |
| `ppq:` / `routstr:` | PayPerQ / Routstr | Crypto-funded API keys |
| `ollama:` / `hf:` | Local | Ollama daemon or built-in local inference engine |

## OS Keyring (`/keys` & `kraut auth`)

<!-- insert:screenshot:providers -->

<!-- insert:screenshot:sandbox-keys -->

Store keys securely in macOS Keychain, Windows Credential Manager, or Linux Secret Service instead of plaintext dotfiles:

- `/keys` inspects active, multiple, and stale keys and lets you paste a new token directly into the keyring.
- Key prefixes auto-route to the right provider (`sk-ant-...` → Anthropic, `sk-or-...` → OpenRouter, etc.).
- When an API call fails (401/402/429), Kraut opens the guided recovery modal to switch keys or models immediately.

## Auto-Routing (`--model auto` & Kev-0.6B)

```sh
kraut --model auto
kraut --model ant:auto:opus-5-5,sonnet-5-6
```

- Routes easy tasks to cheap/local models and keeps review/security tasks on the strongest model (hard safety floor).
- Optional **Kev-0.6B** local decision classifier is opt-in via `/kev` or on first `--model auto` run.
