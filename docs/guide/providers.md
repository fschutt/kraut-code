# Providers, Keyring & Auto-Routing

Kraut Code connects to **32 built-in providers** plus local models using short prefixes:

| Prefix | Provider | Notes |
|---|---|---|
| `ant:` | Anthropic | Claude Opus / Sonnet / Haiku (supports 1h prompt caching) |
| `oai:` | OpenAI | GPT-5 / o-series / Codex |
| `google:` | Google AI Studio | Gemini API (free tier available) |
| `or:` | OpenRouter | Single endpoint including `:free` routes |
| `groq:` | Groq | Fast inference with a generous free tier |
| `opencode:` | OpenCode Zen | Free and subscription routes |
| `github:` | GitHub Models | Prototyping via your GitHub token |
| `nvidia:` | NVIDIA NIM | API catalog |
| `venice:` | Venice AI | Private models and Web3 key minting |
| `hetzner:` | Hetzner | Self-hosted GLM / OpenAI-compatible endpoints |
| `zai:` | Z.AI | GLM models |
| `ppq:` / `routstr:` | PayPerQ / Routstr | Crypto-funded API keys |
| `ollama:` / `hf:` | Local | Ollama daemon or local model weights |

## OS Keyring (`/keys` & `kraut auth`)

<!-- insert:screenshot:providers -->

<!-- insert:screenshot:sandbox-keys -->

Your API keys stay in macOS Keychain, Windows Credential Manager, or Linux Secret Service instead of plaintext dotfiles:

- `/keys` lists active, duplicate, and stale keys and lets you paste a new token straight into the keyring.
- Key prefixes auto-detect the provider (`sk-ant-...` → Anthropic, `sk-or-...` → OpenRouter, etc.).
- If a provider returns `401`, `402`, or `429`, Kraut opens a recovery modal so you can swap keys or switch models without losing your session.

## Auto-Routing (`--model auto` & Decision Model)

```sh
kraut --model auto
kraut --model ant:auto:opus-4-6,sonnet-4-6
```

- Sends simpler prompts to cheaper or local models while keeping code review and security tasks on your strongest model.
- You can fine-tune the optional local **Kev-0.6B** decision classifier on your archived workflow via `/kev` or on your first `--model auto` run.
