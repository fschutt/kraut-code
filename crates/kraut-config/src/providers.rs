use crate::settings::{Settings, resolve_model_alias};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Anthropic,
    OpenAi,
    OpenRouter,
    Gemini,
    Groq,
    DeepSeek,
    Mistral,
    XAi,
    Together,
    Ollama,
    LmStudio,
    HuggingFace,
    Bedrock,
    Vertex,
    Azure,
    Custom,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::OpenRouter => "openrouter",
            Self::Gemini => "gemini",
            Self::Groq => "groq",
            Self::DeepSeek => "deepseek",
            Self::Mistral => "mistral",
            Self::XAi => "xai",
            Self::Together => "together",
            Self::Ollama => "ollama",
            Self::LmStudio => "lmstudio",
            Self::HuggingFace => "huggingface",
            Self::Bedrock => "bedrock",
            Self::Vertex => "vertex",
            Self::Azure => "azure",
            Self::Custom => "custom",
        }
    }
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ProviderKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "openai" => Ok(Self::OpenAi),
            "openrouter" | "open-router" => Ok(Self::OpenRouter),
            "gemini" | "google" => Ok(Self::Gemini),
            "groq" => Ok(Self::Groq),
            "deepseek" | "deep-seek" => Ok(Self::DeepSeek),
            "mistral" => Ok(Self::Mistral),
            "xai" | "x-ai" | "grok" => Ok(Self::XAi),
            "together" | "together-ai" | "togetherai" => Ok(Self::Together),
            "ollama" => Ok(Self::Ollama),
            "lmstudio" | "lm-studio" | "lm_studio" => Ok(Self::LmStudio),
            "hf" | "huggingface" | "hugging-face" | "local" => Ok(Self::HuggingFace),
            "bedrock" | "amazon-bedrock" | "aws-bedrock" => Ok(Self::Bedrock),
            "vertex" | "google-vertex" => Ok(Self::Vertex),
            "azure" | "azure-openai" | "foundry" => Ok(Self::Azure),
            "custom" | "openai-compatible" => Ok(Self::Custom),
            other => Err(format!("unknown provider kind '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderCategory {
    Frontier,
    Local,
    Private,
    Cloud,
}

impl ProviderCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Frontier => "frontier",
            Self::Local => "local",
            Self::Private => "private",
            Self::Cloud => "cloud",
        }
    }

    pub fn heading(self) -> &'static str {
        match self {
            Self::Frontier => "Frontier & Aggregators",
            Self::Local => "Local (Offline / Built-in Engine)",
            Self::Private => "Private / ZDR / EU / TEE / Abliterated",
            Self::Cloud => "Enterprise Cloud",
        }
    }
}

impl std::str::FromStr for ProviderCategory {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "frontier" | "api" | "aggregators" => Ok(Self::Frontier),
            "local" | "offline" | "self-hosted" => Ok(Self::Local),
            "private" | "zdr" | "eu" | "tee" | "abliterated" | "uncensored" => Ok(Self::Private),
            "cloud" | "enterprise" => Ok(Self::Cloud),
            other => Err(format!(
                "unknown category '{other}' (expected: frontier, local, private, cloud)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderMeta {
    pub category: ProviderCategory,
    pub privacy: &'static str,
    pub aliases: &'static [&'static str],
    pub docs_url: &'static str,
    pub notes: &'static str,
}

/// Documentation, privacy posture, aliases, and setup URL for any built-in or custom provider.
pub fn provider_meta(id: &str) -> ProviderMeta {
    match canonical_provider_id(id).as_str() {
        "anthropic" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Commercial API",
            aliases: &["ant", "claude", "anthropic"],
            docs_url: "https://console.anthropic.com/settings/keys",
            notes: "Claude models (aliases: opus, sonnet, haiku, fable). Extended thinking & prompt caching.",
        },
        "openai" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Commercial API",
            aliases: &["oai", "openai"],
            docs_url: "https://platform.openai.com/api-keys",
            notes: "GPT-5, GPT-4.1, o3, o4-mini via Chat Completions SSE.",
        },
        "openrouter" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Routing-dependent",
            aliases: &["or", "openrouter"],
            docs_url: "https://openrouter.ai/keys",
            notes: "Unified aggregator for 200+ models; supports ZDR routing in account prefs.",
        },
        "gemini" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Commercial API",
            aliases: &["gem", "gemini", "google"],
            docs_url: "https://aistudio.google.com/apikey",
            notes: "Native Gemini streamGenerateContent SSE with thinking & tool calls.",
        },
        "groq" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "No training",
            aliases: &["groq"],
            docs_url: "https://console.groq.com/keys",
            notes: "Ultra-fast LPU inference for Llama, Qwen, and DeepSeek distills.",
        },
        "deepseek" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Commercial API",
            aliases: &["ds", "deepseek"],
            docs_url: "https://platform.deepseek.com/api_keys",
            notes: "DeepSeek Chat & Reasoner (R1).",
        },
        "mistral" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "EU (France)",
            aliases: &["mistral"],
            docs_url: "https://console.mistral.ai/api-keys",
            notes: "Mistral Large, Codestral, Devstral.",
        },
        "xai" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "Commercial API",
            aliases: &["xai"],
            docs_url: "https://console.x.ai/",
            notes: "Grok models via OpenAI-compatible API.",
        },
        "together" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "No training",
            aliases: &["together"],
            docs_url: "https://api.together.ai/settings/api-keys",
            notes: "Fast open-weight hosting (Qwen3-Coder, Llama).",
        },
        "fireworks" => ProviderMeta {
            category: ProviderCategory::Frontier,
            privacy: "ZDR option",
            aliases: &["fw", "fireworks"],
            docs_url: "https://fireworks.ai/account/api-keys",
            notes: "High-throughput open-weight & coding models.",
        },
        "ollama" => ProviderMeta {
            category: ProviderCategory::Local,
            privacy: "Local · Offline",
            aliases: &["ollama"],
            docs_url: "https://ollama.com/library",
            notes: "Connects to local Ollama server (localhost:11434/v1). Auto-enables raw tag parser.",
        },
        "lmstudio" => ProviderMeta {
            category: ProviderCategory::Local,
            privacy: "Local · Offline",
            aliases: &["lms", "lmstudio"],
            docs_url: "https://lmstudio.ai/docs/app/api",
            notes: "Connects to local LM Studio server (localhost:1234/v1).",
        },
        "huggingface" => ProviderMeta {
            category: ProviderCategory::Local,
            privacy: "Local · Offline",
            aliases: &["hf", "huggingface", "local"],
            docs_url: "https://huggingface.co/models",
            notes: "Built-in Unsloth-style local engine (MLX on Apple Silicon, llama-server/PyTorch elsewhere). Use --auto-install.",
        },
        "venice" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "ZDR · Abliterated",
            aliases: &["venice", "veniceai"],
            docs_url: "https://venice.ai/settings/api",
            notes: "Zero data retention by default. Hosts abliterated/uncensored GLM 5.3 (abliteration-abliterated-model-large-v2).",
        },
        "hetzner" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "EU / GDPR",
            aliases: &["hetzner", "htz"],
            docs_url: "https://console.hetzner.cloud/",
            notes: "Hetzner AI Inference API in EU datacenters (OpenAI-compatible).",
        },
        "zai" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "Open-weight API",
            aliases: &["zai", "z.ai", "zhipu", "glm"],
            docs_url: "https://z.ai/",
            notes: "Official Z.ai API for GLM-5.3, GLM-5, GLM-4.7 (supports native glm47 tags too).",
        },
        "scaleway" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "EU · ZDR default",
            aliases: &["scaleway", "scw"],
            docs_url: "https://console.scaleway.com/generative-api/models",
            notes: "EU-headquartered (France) serverless Generative APIs with ZDR by default.",
        },
        "nebius" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "EU · Opt-in ZDR",
            aliases: &["nebius"],
            docs_url: "https://studio.nebius.ai/settings/api-keys",
            notes: "Nebius Token Factory GPU cloud; no training, org-level ZDR toggle.",
        },
        "chutes" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "ZDR · TEE opt",
            aliases: &["chutes"],
            docs_url: "https://chutes.ai/",
            notes: "Strict ZDR, confidential_compute TEE-tagged & uncensored open-weight models.",
        },
        "nanogpt" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "Fail-closed ZDR · Crypto",
            aliases: &["nanogpt", "nano-gpt"],
            docs_url: "https://nano-gpt.com/api",
            notes: "1000+ model aggregator with fail-closed ZDR routing; accepts XMR/BTC/USDT.",
        },
        "ppq" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "No-account · Crypto",
            aliases: &["ppq", "payperq"],
            docs_url: "https://ppq.ai/api-docs",
            notes: "Pay-per-query OpenAI/Anthropic gateway; top up with Lightning, BTC, XMR, or SOL.",
        },
        "routstr" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "Cashu eCash · No-KYC",
            aliases: &["routstr"],
            docs_url: "https://routstr.com/",
            notes: "OpenAI-compatible proxy supporting anonymous Cashu eCash micropayments.",
        },
        "tinfoil" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "ZDR · TEE enclave",
            aliases: &["tinfoil"],
            docs_url: "https://tinfoil.sh/",
            notes: "Hardware-enforced confidential computing with cryptographic attestation.",
        },
        "phala" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "TEE · Verifiable",
            aliases: &["phala", "redpill"],
            docs_url: "https://cloud.phala.network/",
            notes: "Phala / RedPill TEE-wrapped confidential inference & signed receipts.",
        },
        "featherless" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "No training",
            aliases: &["featherless"],
            docs_url: "https://featherless.ai/account/api-keys",
            notes: "Serverless open-weight & uncensored HuggingFace model catalog.",
        },
        "arcee" => ProviderMeta {
            category: ProviderCategory::Private,
            privacy: "Enterprise Open",
            aliases: &["arcee"],
            docs_url: "https://app.arcee.ai/",
            notes: "Arcee AI open & enterprise coding/reasoning models.",
        },
        "bedrock" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "AWS IAM / VPC",
            aliases: &["bedrock"],
            docs_url: "https://aws.amazon.com/bedrock/",
            notes: "Requires an OpenAI-compatible proxy baseUrl in ~/.kraut/providers.json (native EventStream not bundled).",
        },
        "vertex" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "GCP IAM / VPC",
            aliases: &["vertex"],
            docs_url: "https://cloud.google.com/vertex-ai",
            notes: "Requires an OpenAI-compatible proxy baseUrl in ~/.kraut/providers.json.",
        },
        "opencode" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "OpenCode Zen / Free tier",
            aliases: &["oc", "zen"],
            docs_url: "https://opencode.ai/zen",
            notes: "OpenCode subscription & rotating `-free` models via OPENCODE_API_KEY (oc_sk_...).",
        },
        "github" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "GitHub PAT",
            aliases: &["ghmodels", "gh-models"],
            docs_url: "https://github.com/marketplace/models",
            notes: "Free prototyping via GITHUB_TOKEN on models.github.ai/inference.",
        },
        "nvidia" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "NVIDIA NIM",
            aliases: &["nim", "nv"],
            docs_url: "https://build.nvidia.com/",
            notes: "NVIDIA API Catalog free prototyping credits via NVIDIA_API_KEY (nvapi-...).",
        },
        "azure" => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "Azure Enterprise",
            aliases: &["azure", "foundry"],
            docs_url: "https://ai.azure.com/",
            notes: "Set your Azure deployment baseUrl in ~/.kraut/providers.json.",
        },
        _ => ProviderMeta {
            category: ProviderCategory::Cloud,
            privacy: "Custom",
            aliases: &[],
            docs_url: "https://krautcode.app",
            notes: "Custom provider from ~/.kraut/providers.json or ~/.config/opencode/opencode.json.",
        },
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderDescriptor {
    pub id: &'static str,
    pub display_name: &'static str,
    pub kind: ProviderKind,
    pub default_base_url: &'static str,
    pub env_vars: &'static [&'static str],
    pub needs_api_key: bool,
    pub sample_models: &'static [&'static str],
}

pub const BUILTIN_PROVIDERS: &[ProviderDescriptor] = &[
    ProviderDescriptor {
        id: "anthropic",
        display_name: "Anthropic",
        kind: ProviderKind::Anthropic,
        default_base_url: "https://api.anthropic.com",
        env_vars: &["KRAUT_API_KEY", "ANTHROPIC_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-haiku-4-5-20251001",
        ],
    },
    ProviderDescriptor {
        id: "openai",
        display_name: "OpenAI",
        kind: ProviderKind::OpenAi,
        default_base_url: "https://api.openai.com/v1",
        env_vars: &["OPENAI_API_KEY"],
        needs_api_key: true,
        sample_models: &["gpt-5", "gpt-5-mini", "gpt-4.1", "o3", "o4-mini"],
    },
    ProviderDescriptor {
        id: "openrouter",
        display_name: "OpenRouter",
        kind: ProviderKind::OpenRouter,
        default_base_url: "https://openrouter.ai/api/v1",
        env_vars: &["OPENROUTER_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "anthropic/claude-sonnet-4",
            "openai/gpt-5",
            "google/gemini-2.5-pro",
            "deepseek/deepseek-r1",
        ],
    },
    ProviderDescriptor {
        id: "gemini",
        display_name: "Google Gemini",
        kind: ProviderKind::Gemini,
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        env_vars: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        needs_api_key: true,
        sample_models: &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.0-flash"],
    },
    ProviderDescriptor {
        id: "groq",
        display_name: "Groq",
        kind: ProviderKind::Groq,
        default_base_url: "https://api.groq.com/openai/v1",
        env_vars: &["GROQ_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "llama-3.3-70b-versatile",
            "qwen/qwen3-32b",
            "deepseek-r1-distill-llama-70b",
        ],
    },
    ProviderDescriptor {
        id: "deepseek",
        display_name: "DeepSeek",
        kind: ProviderKind::DeepSeek,
        default_base_url: "https://api.deepseek.com/v1",
        env_vars: &["DEEPSEEK_API_KEY"],
        needs_api_key: true,
        sample_models: &["deepseek-chat", "deepseek-reasoner"],
    },
    ProviderDescriptor {
        id: "mistral",
        display_name: "Mistral AI",
        kind: ProviderKind::Mistral,
        default_base_url: "https://api.mistral.ai/v1",
        env_vars: &["MISTRAL_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "mistral-large-latest",
            "codestral-latest",
            "devstral-small-latest",
        ],
    },
    ProviderDescriptor {
        id: "xai",
        display_name: "xAI",
        kind: ProviderKind::XAi,
        default_base_url: "https://api.x.ai/v1",
        env_vars: &["XAI_API_KEY"],
        needs_api_key: true,
        sample_models: &["grok-3", "grok-3-mini", "grok-code-fast-1"],
    },
    ProviderDescriptor {
        id: "together",
        display_name: "Together AI",
        kind: ProviderKind::Together,
        default_base_url: "https://api.together.xyz/v1",
        env_vars: &["TOGETHER_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "Qwen/Qwen3-Coder-480B-A35B-Instruct-FP8",
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        ],
    },
    ProviderDescriptor {
        id: "fireworks",
        display_name: "Fireworks AI",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.fireworks.ai/inference/v1",
        env_vars: &["FIREWORKS_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "accounts/fireworks/models/qwen3-coder-480b-a35b-instruct",
            "accounts/fireworks/models/deepseek-r1",
        ],
    },
    ProviderDescriptor {
        id: "ollama",
        display_name: "Ollama (local)",
        kind: ProviderKind::Ollama,
        default_base_url: "http://localhost:11434/v1",
        env_vars: &["OLLAMA_API_KEY"],
        needs_api_key: false,
        sample_models: &["qwen3-coder", "llama3.3", "deepseek-r1", "gemma3"],
    },
    ProviderDescriptor {
        id: "lmstudio",
        display_name: "LM Studio (local)",
        kind: ProviderKind::LmStudio,
        default_base_url: "http://localhost:1234/v1",
        env_vars: &["LMSTUDIO_API_KEY", "LM_STUDIO_API_KEY"],
        needs_api_key: false,
        sample_models: &["local-model"],
    },
    ProviderDescriptor {
        id: "huggingface",
        display_name: "HuggingFace (local)",
        kind: ProviderKind::HuggingFace,
        default_base_url: "http://127.0.0.1:8080/v1",
        env_vars: &["HF_TOKEN", "HUGGING_FACE_HUB_TOKEN"],
        needs_api_key: false,
        sample_models: &["gemma", "qwen3-8b", "llama3.2", "deepseek-r1"],
    },
    // Private / Zero-Data-Retention / EU / TEE / Abliterated OpenAI-compatible providers
    ProviderDescriptor {
        id: "venice",
        display_name: "Venice.ai (ZDR)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.venice.ai/api/v1",
        env_vars: &["VENICE_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "abliteration-abliterated-model-large-v2",
            "z-ai-glm-5-3",
            "z-ai-glm-5-3-flash",
            "glm-5-3-flash-uncensored",
        ],
    },
    ProviderDescriptor {
        id: "hetzner",
        display_name: "Hetzner AI (EU)",
        kind: ProviderKind::Custom,
        default_base_url: "https://inference.hetzner.com/v1",
        env_vars: &["HETZNER_INFERENCE_TOKEN", "HETZNER_API_KEY"],
        needs_api_key: true,
        sample_models: &["glm-5.3", "qwen3-coder"],
    },
    ProviderDescriptor {
        id: "zai",
        display_name: "Z.ai (GLM)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.z.ai/api/paas/v4",
        env_vars: &["ZAI_API_KEY", "ZHIPU_API_KEY"],
        needs_api_key: true,
        sample_models: &["glm-5.3", "glm-5", "glm-4.7"],
    },
    ProviderDescriptor {
        id: "scaleway",
        display_name: "Scaleway (EU/ZDR)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.scaleway.ai/v1",
        env_vars: &["SCW_SECRET_KEY", "SCALEWAY_API_KEY"],
        needs_api_key: true,
        sample_models: &["qwen3-coder-30b-a3b-instruct", "llama-3.3-70b-instruct"],
    },
    ProviderDescriptor {
        id: "nebius",
        display_name: "Nebius Token Factory",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.tokenfactory.nebius.com/v1",
        env_vars: &["NEBIUS_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "deepseek-ai/DeepSeek-R1",
            "Qwen/Qwen3-Coder-480B-A35B-Instruct",
        ],
    },
    ProviderDescriptor {
        id: "chutes",
        display_name: "Chutes (ZDR/TEE)",
        kind: ProviderKind::Custom,
        default_base_url: "https://llm.chutes.ai/v1",
        env_vars: &["CHUTES_API_KEY"],
        needs_api_key: true,
        sample_models: &["zai-org/GLM-5", "deepseek-ai/DeepSeek-R1"],
    },
    ProviderDescriptor {
        id: "nanogpt",
        display_name: "NanoGPT (ZDR)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.nano-gpt.com/api/v1",
        env_vars: &["NANOGPT_API_KEY"],
        needs_api_key: true,
        sample_models: &["zai-org/glm-5", "deepseek/deepseek-r1"],
    },
    ProviderDescriptor {
        id: "ppq",
        display_name: "PayPerQ (Lightning/Crypto)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.ppq.ai/v1",
        env_vars: &["PPQ_API_KEY"],
        needs_api_key: true,
        sample_models: &["claude-sonnet-4-5", "gpt-5", "deepseek-r1"],
    },
    ProviderDescriptor {
        id: "routstr",
        display_name: "Routstr (Cashu eCash)",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.routstr.com/v1",
        env_vars: &["ROUTSTR_API_KEY"],
        needs_api_key: true,
        sample_models: &["deepseek/deepseek-r1", "anthropic/claude-sonnet-4"],
    },
    ProviderDescriptor {
        id: "tinfoil",
        display_name: "Tinfoil (TEE)",
        kind: ProviderKind::Custom,
        default_base_url: "https://inference.tinfoil.sh/v1",
        env_vars: &["TINFOIL_API_KEY"],
        needs_api_key: true,
        sample_models: &["llama3-3-70b", "deepseek-r1-0528"],
    },
    ProviderDescriptor {
        id: "phala",
        display_name: "Phala / RedPill (TEE)",
        kind: ProviderKind::Custom,
        default_base_url: "https://inference.phala.com/v1",
        env_vars: &["PHALA_API_KEY", "REDPILL_API_KEY"],
        needs_api_key: true,
        sample_models: &["deepseek/deepseek-r1", "phala/gpt-oss-120b"],
    },
    ProviderDescriptor {
        id: "featherless",
        display_name: "Featherless AI",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.featherless.ai/v1",
        env_vars: &["FEATHERLESS_API_KEY"],
        needs_api_key: true,
        sample_models: &["Qwen/Qwen3-Coder-30B-A3B-Instruct"],
    },
    ProviderDescriptor {
        id: "arcee",
        display_name: "Arcee AI",
        kind: ProviderKind::Custom,
        default_base_url: "https://api.arcee.ai/api/v1",
        env_vars: &["ARCEE_API_KEY", "ARCEE_TOKEN"],
        needs_api_key: true,
        sample_models: &["virtuoso-large", "coder-large"],
    },
    ProviderDescriptor {
        id: "bedrock",
        display_name: "Amazon Bedrock",
        kind: ProviderKind::Bedrock,
        default_base_url: "https://bedrock-runtime.us-east-1.amazonaws.com",
        env_vars: &["AWS_BEARER_TOKEN_BEDROCK", "AWS_ACCESS_KEY_ID"],
        needs_api_key: true,
        sample_models: &["anthropic.claude-sonnet-4-20250514-v1:0"],
    },
    ProviderDescriptor {
        id: "vertex",
        display_name: "Google Vertex AI",
        kind: ProviderKind::Vertex,
        default_base_url: "https://us-central1-aiplatform.googleapis.com",
        env_vars: &["VERTEX_API_KEY", "GOOGLE_CLOUD_PROJECT"],
        needs_api_key: true,
        sample_models: &["claude-sonnet-4@20250514", "gemini-2.5-pro"],
    },
    ProviderDescriptor {
        id: "opencode",
        display_name: "OpenCode Zen",
        kind: ProviderKind::Custom,
        default_base_url: "https://opencode.ai/zen/v1",
        env_vars: &["OPENCODE_API_KEY"],
        needs_api_key: true,
        sample_models: &[
            "deepseek-v4-flash-free",
            "nemotron-3-ultra-free",
            "mimo-v2.5-free",
            "big-pickle",
        ],
    },
    ProviderDescriptor {
        id: "github",
        display_name: "GitHub Models",
        kind: ProviderKind::Custom,
        default_base_url: "https://models.github.ai/inference",
        env_vars: &["GITHUB_TOKEN"],
        needs_api_key: true,
        sample_models: &["openai/gpt-4.1", "meta/llama-3.3-70b-instruct"],
    },
    ProviderDescriptor {
        id: "nvidia",
        display_name: "NVIDIA NIM / API Catalog",
        kind: ProviderKind::Custom,
        default_base_url: "https://integrate.api.nvidia.com/v1",
        env_vars: &["NVIDIA_API_KEY"],
        needs_api_key: true,
        sample_models: &["nvidia/llama-3.3-nemotron-super-49b-v1"],
    },
    ProviderDescriptor {
        id: "azure",
        display_name: "Azure OpenAI / Foundry",
        kind: ProviderKind::Azure,
        default_base_url: "https://api.openai.com/v1",
        env_vars: &["AZURE_OPENAI_API_KEY", "AZURE_API_KEY"],
        needs_api_key: true,
        sample_models: &["gpt-4.1", "gpt-5", "o4-mini"],
    },
];

/// Map common aliases to the canonical provider id.
pub fn canonical_provider_id(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ant" | "claude" | "anthropic" => "anthropic".to_string(),
        "oai" | "openai" => "openai".to_string(),
        "or" | "openrouter" | "open-router" => "openrouter".to_string(),
        "gem" | "gemini" | "google" => "gemini".to_string(),
        "ds" | "deepseek" | "deep-seek" => "deepseek".to_string(),
        "x-ai" => "xai".to_string(),
        "oc" | "zen" | "opencode" => "opencode".to_string(),
        "ghmodels" | "gh-models" | "github" | "github-models" => "github".to_string(),
        "nim" | "nv" | "nvidia" => "nvidia".to_string(),
        "together-ai" | "togetherai" => "together".to_string(),
        "fw" | "fireworks" | "fireworks-ai" => "fireworks".to_string(),
        "lms" | "lmstudio" | "lm-studio" | "lm_studio" => "lmstudio".to_string(),
        "hf" | "huggingface" | "hugging-face" | "local" => "huggingface".to_string(),
        "venice" | "veniceai" => "venice".to_string(),
        "hetzner" | "htz" => "hetzner".to_string(),
        "zai" | "z.ai" | "zhipu" | "glm" => "zai".to_string(),
        "scaleway" | "scw" => "scaleway".to_string(),
        "nebius" => "nebius".to_string(),
        "chutes" => "chutes".to_string(),
        "nanogpt" | "nano-gpt" => "nanogpt".to_string(),
        "ppq" | "payperq" => "ppq".to_string(),
        "routstr" => "routstr".to_string(),
        "tinfoil" => "tinfoil".to_string(),
        "phala" | "redpill" => "phala".to_string(),
        "featherless" => "featherless".to_string(),
        "arcee" => "arcee".to_string(),
        "ollama" => "ollama".to_string(),
        "amazon-bedrock" | "aws-bedrock" => "bedrock".to_string(),
        "google-vertex" => "vertex".to_string(),
        "azure-openai" | "foundry" => "azure".to_string(),
        other => other.to_string(),
    }
}

/// Look up a built-in provider descriptor by id or alias.
pub fn builtin_provider(id: &str) -> Option<&'static ProviderDescriptor> {
    let canonical = canonical_provider_id(id);
    BUILTIN_PROVIDERS.iter().find(|d| d.id == canonical)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub kind: Option<ProviderKind>,
    #[serde(default, alias = "baseURL", alias = "url")]
    pub base_url: Option<String>,
    #[serde(default, alias = "apiKey")]
    pub api_key: Option<String>,
    #[serde(default, alias = "apiKeyEnv", alias = "envKey")]
    pub api_key_env: Option<String>,
    #[serde(default, alias = "defaultModel")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default, alias = "bearerAuth")]
    pub bearer_auth: Option<bool>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl ProviderConfig {
    fn merge_from(&mut self, overlay: ProviderConfig) {
        if overlay.kind.is_some() {
            self.kind = overlay.kind;
        }
        if overlay.base_url.is_some() {
            self.base_url = overlay.base_url;
        }
        if overlay.api_key.is_some() {
            self.api_key = overlay.api_key;
        }
        if overlay.api_key_env.is_some() {
            self.api_key_env = overlay.api_key_env;
        }
        if overlay.default_model.is_some() {
            self.default_model = overlay.default_model;
        }
        if !overlay.models.is_empty() {
            for m in overlay.models {
                if !self.models.contains(&m) {
                    self.models.push(m);
                }
            }
        }
        for (k, v) in overlay.headers {
            self.headers.insert(k, v);
        }
        if overlay.bearer_auth.is_some() {
            self.bearer_auth = overlay.bearer_auth;
        }
        for (k, v) in overlay.extra {
            self.extra.insert(k, v);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProvidersFile {
    #[serde(default, alias = "defaultProvider")]
    pub default_provider: Option<String>,
    #[serde(default, alias = "defaultModel")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderConfig>,
}

impl ProvidersFile {
    /// Load providers from (low -> high precedence):
    /// 1. `~/.config/opencode/opencode.json` (`provider` object)
    /// 2. `~/.kraut/providers.json`
    /// 3. `<cwd>/.kraut/providers.json`
    pub fn load(cwd: &Path) -> Self {
        let home = dirs::home_dir();
        let opencode_path = home
            .as_ref()
            .map(|h| h.join(".config").join("opencode").join("opencode.json"));
        let user_path = home
            .as_ref()
            .map(|h| h.join(".kraut").join("providers.json"));
        let project_path = Some(cwd.join(".kraut").join("providers.json"));
        Self::load_from_paths(
            opencode_path.as_deref(),
            user_path.as_deref(),
            project_path.as_deref(),
        )
    }

    pub fn load_from_paths(
        opencode_path: Option<&Path>,
        user_path: Option<&Path>,
        project_path: Option<&Path>,
    ) -> Self {
        let mut combined = Self::default();

        if let Some(path) = opencode_path
            && path.is_file()
            && let Ok(text) = std::fs::read_to_string(path)
            && let Ok(val) = serde_json::from_str::<Value>(&text)
        {
            for (id, cfg) in Self::parse_opencode_json(&val) {
                combined.upsert(id, cfg);
            }
            if combined.default_model.is_none()
                && let Some(m) = val.get("model").and_then(Value::as_str)
                && !m.trim().is_empty()
            {
                combined.default_model = Some(m.trim().to_string());
            }
        }

        for path in [user_path, project_path].into_iter().flatten() {
            if path.is_file()
                && let Ok(text) = std::fs::read_to_string(path)
                && let Ok(file) = Self::parse_kraut_providers_json(&text)
            {
                combined.merge_from(file);
            }
        }

        combined
    }

    /// Parse a Kraut `providers.json` document (accepts either `{ "providers": { ... } }` or a
    /// flat `{ "openai": { ... } }` map).
    pub fn parse_kraut_providers_json(text: &str) -> Result<Self, serde_json::Error> {
        let val: Value = serde_json::from_str(text)?;
        if let Some(obj) = val.as_object()
            && (obj.contains_key("providers")
                || obj.contains_key("default_provider")
                || obj.contains_key("defaultProvider")
                || obj.contains_key("default_model")
                || obj.contains_key("defaultModel"))
        {
            return serde_json::from_value(val);
        }
        let map: BTreeMap<String, ProviderConfig> = serde_json::from_value(val)?;
        Ok(Self {
            providers: map,
            ..Default::default()
        })
    }

    /// Parse an OpenCode-compatible `opencode.json` `provider` object into `ProviderConfig`s.
    pub fn parse_opencode_json(val: &Value) -> BTreeMap<String, ProviderConfig> {
        let mut out = BTreeMap::new();
        let Some(providers) = val.get("provider").and_then(Value::as_object) else {
            return out;
        };
        for (raw_id, entry) in providers {
            let Some(obj) = entry.as_object() else {
                continue;
            };
            let id = canonical_provider_id(raw_id);
            let mut cfg = ProviderConfig::default();

            if let Some(npm) = obj.get("npm").and_then(Value::as_str) {
                cfg.kind =
                    infer_kind_from_npm(npm).or_else(|| builtin_provider(&id).map(|d| d.kind));
            } else {
                cfg.kind = builtin_provider(&id).map(|d| d.kind);
            }

            if let Some(opts) = obj.get("options").and_then(Value::as_object) {
                if let Some(url) = opts
                    .get("baseURL")
                    .or_else(|| opts.get("base_url"))
                    .and_then(Value::as_str)
                {
                    let trimmed = url.trim();
                    if !trimmed.is_empty() {
                        cfg.base_url = Some(trimmed.to_string());
                    }
                }
                if let Some(key) = opts
                    .get("apiKey")
                    .or_else(|| opts.get("api_key"))
                    .and_then(Value::as_str)
                {
                    let trimmed = key.trim();
                    if let Some(env_name) = extract_env_ref(trimmed) {
                        cfg.api_key_env = Some(env_name.to_string());
                    } else if !trimmed.is_empty() {
                        cfg.api_key = Some(trimmed.to_string());
                    }
                }
                if let Some(headers) = opts.get("headers").and_then(Value::as_object) {
                    for (hk, hv) in headers {
                        if let Some(s) = hv.as_str() {
                            cfg.headers.insert(hk.clone(), s.to_string());
                        }
                    }
                }
            }

            match obj.get("models") {
                Some(Value::Object(models_map)) => {
                    cfg.models = models_map.keys().cloned().collect();
                }
                Some(Value::Array(models_arr)) => {
                    cfg.models = models_arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                }
                _ => {}
            }

            for (k, v) in obj {
                if !matches!(k.as_str(), "npm" | "options" | "models") {
                    cfg.extra.insert(k.clone(), v.clone());
                }
            }

            out.insert(id, cfg);
        }
        out
    }

    pub fn upsert(&mut self, id: String, cfg: ProviderConfig) {
        let key = canonical_provider_id(&id);
        match self.providers.get_mut(&key) {
            Some(existing) => existing.merge_from(cfg),
            None => {
                self.providers.insert(key, cfg);
            }
        }
    }

    pub fn merge_from(&mut self, other: ProvidersFile) {
        if other.default_provider.is_some() {
            self.default_provider = other.default_provider;
        }
        if other.default_model.is_some() {
            self.default_model = other.default_model;
        }
        for (id, cfg) in other.providers {
            self.upsert(id, cfg);
        }
    }

    pub fn get(&self, id: &str) -> Option<&ProviderConfig> {
        let key = canonical_provider_id(id);
        self.providers
            .get(&key)
            .or_else(|| self.providers.get(id))
            .or_else(|| {
                self.providers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&key))
                    .map(|(_, v)| v)
            })
    }

    pub fn custom_ids(&self) -> HashSet<String> {
        self.providers.keys().cloned().collect()
    }

    pub fn user_path() -> Option<PathBuf> {
        dirs::home_dir().map(|h| h.join(".kraut").join("providers.json"))
    }

    pub fn save_user(&self) -> std::io::Result<()> {
        let path = Self::user_path().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "could not resolve home directory",
            )
        })?;
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }
}

fn infer_kind_from_npm(npm: &str) -> Option<ProviderKind> {
    let lower = npm.to_ascii_lowercase();
    if lower.contains("anthropic") {
        Some(ProviderKind::Anthropic)
    } else if lower.contains("google") || lower.contains("gemini") {
        Some(ProviderKind::Gemini)
    } else if lower.contains("openai-compatible") {
        Some(ProviderKind::Custom)
    } else if lower.contains("openai") {
        Some(ProviderKind::OpenAi)
    } else if lower.contains("bedrock") {
        Some(ProviderKind::Bedrock)
    } else if lower.contains("vertex") {
        Some(ProviderKind::Vertex)
    } else if lower.contains("azure") {
        Some(ProviderKind::Azure)
    } else if lower.contains("mistral") {
        Some(ProviderKind::Mistral)
    } else if lower.contains("groq") {
        Some(ProviderKind::Groq)
    } else {
        None
    }
}

/// Extract `VAR` from OpenCode `{env:VAR}` syntax.
pub fn extract_env_ref(raw: &str) -> Option<&str> {
    raw.trim()
        .strip_prefix("{env:")
        .and_then(|s| s.strip_suffix('}'))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn non_empty_trimmed(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn lookup_env_var(name: &str, settings: &Settings) -> Option<String> {
    if let Ok(v) = std::env::var(name)
        && let Some(t) = non_empty_trimmed(&v)
    {
        return Some(t);
    }
    if let Some(v) = settings.env.get(name)
        && let Some(t) = non_empty_trimmed(v)
    {
        return Some(t);
    }
    None
}

/// Resolve an Anthropic OAuth / proxy bearer token from `ANTHROPIC_AUTH_TOKEN`.
pub fn resolve_anthropic_auth_token(settings: &Settings) -> Option<String> {
    lookup_env_var("ANTHROPIC_AUTH_TOKEN", settings)
}

/// Report where a provider's credential comes from without returning the secret value.
pub fn describe_auth_source(
    desc: Option<&ProviderDescriptor>,
    custom_cfg: Option<&ProviderConfig>,
    settings: &Settings,
) -> Option<String> {
    if let Some(cfg) = custom_cfg {
        if let Some(raw) = cfg.api_key.as_deref() {
            if let Some(var) = extract_env_ref(raw) {
                if std::env::var(var)
                    .ok()
                    .is_some_and(|v| !v.trim().is_empty())
                {
                    return Some(format!("env:{var}"));
                }
            } else if !raw.trim().is_empty() {
                return Some("providers.json".to_string());
            }
        }
        if let Some(env_name) = cfg.api_key_env.as_deref()
            && std::env::var(env_name)
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
        {
            return Some(format!("env:{env_name}"));
        }
    }
    if let Some(d) = desc {
        for var in d.env_vars {
            if std::env::var(var)
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
            {
                return Some(format!("env:{var}"));
            }
            if settings.env.get(*var).is_some_and(|v| !v.trim().is_empty()) {
                return Some(format!("settings.env:{var}"));
            }
        }
        if d.id == "anthropic" && resolve_anthropic_auth_token(settings).is_some() {
            return Some("env:ANTHROPIC_AUTH_TOKEN".to_string());
        }
        if crate::keyring_store::get_api_key(d.id).is_some() {
            return Some(format!("keyring:{}", d.id));
        }
        if d.id == "anthropic"
            && let Some(home) = dirs::home_dir()
        {
            for rel in [".config/kraut/key", ".config/mini-cc/key"] {
                if home.join(rel).is_file() {
                    return Some(format!("file:~/{rel}"));
                }
            }
        }
        if !d.needs_api_key {
            return Some("local".to_string());
        }
    }
    None
}

/// Resolve an API key for a provider without ever printing or leaking secrets.
pub fn resolve_provider_key(
    desc: Option<&ProviderDescriptor>,
    custom_cfg: Option<&ProviderConfig>,
    settings: &Settings,
) -> Option<String> {
    if let Some(cfg) = custom_cfg {
        if let Some(raw_key) = cfg.api_key.as_deref() {
            if let Some(env_name) = extract_env_ref(raw_key) {
                if let Some(v) = lookup_env_var(env_name, settings) {
                    return Some(v);
                }
            } else if let Some(v) = non_empty_trimmed(raw_key) {
                return Some(v);
            }
        }
        if let Some(env_name) = cfg.api_key_env.as_deref()
            && let Some(v) = lookup_env_var(env_name, settings)
        {
            return Some(v);
        }
    }

    if let Some(d) = desc {
        for var in d.env_vars {
            if let Some(v) = lookup_env_var(var, settings) {
                return Some(v);
            }
        }
    }

    let is_anthropic = desc.is_some_and(|d| d.kind == ProviderKind::Anthropic)
        || custom_cfg.is_some_and(|c| c.kind == Some(ProviderKind::Anthropic));
    if is_anthropic && let Some(token) = resolve_anthropic_auth_token(settings) {
        return Some(token);
    }

    if let Some(d) = desc
        && let Some(k) = crate::keyring_store::get_api_key(d.id)
    {
        return Some(k);
    }

    if is_anthropic {
        if let Some(home) = dirs::home_dir() {
            for rel in [".config/kraut/key", ".config/mini-cc/key"] {
                let p = home.join(rel);
                if p.is_file()
                    && let Ok(content) = std::fs::read_to_string(&p)
                    && let Some(t) = non_empty_trimmed(&content)
                {
                    return Some(t);
                }
            }
        }
        if let Some(helper) = settings.api_key_helper.as_deref()
            && let Ok(out) = std::process::Command::new("sh")
                .arg("-c")
                .arg(helper)
                .output()
            && out.status.success()
            && let Some(t) = non_empty_trimmed(&String::from_utf8_lossy(&out.stdout))
        {
            return Some(t);
        }
    }

    None
}

/// Parse a `provider:model` or `provider/model` spec while preserving Claude aliases (`opus`,
/// `sonnet`, `haiku`, `fable`) as Anthropic models.
pub fn parse_model_spec(raw: &str, default_provider: Option<&str>) -> (String, String) {
    let empty = HashSet::new();
    parse_model_spec_with_custom(raw, default_provider, &empty)
}

/// Same as `parse_model_spec`, also recognizing custom provider ids defined in `providers.json`.
pub fn parse_model_spec_with_custom(
    raw: &str,
    default_provider: Option<&str>,
    custom_provider_ids: &HashSet<String>,
) -> (String, String) {
    let trimmed = raw.trim();
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "opus" | "sonnet" | "haiku" | "fable"
    ) {
        return ("anthropic".to_string(), resolve_model_alias(trimmed));
    }

    // Check `provider:model` first so values like `hf:google/gemma-3-4b-it` or
    // `or:anthropic/claude-sonnet-4` do not split on the inner `/`.
    // Only split on `:` when the prefix matches a known builtin provider/alias or custom id.
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let prefix_trim = prefix.trim();
        let rest_trim = rest.trim();
        if !prefix_trim.is_empty() && !rest_trim.is_empty() {
            let canonical = canonical_provider_id(prefix_trim);
            let is_builtin = builtin_provider(&canonical).is_some();
            let is_custom = custom_provider_ids.contains(&canonical)
                || custom_provider_ids.contains(prefix_trim);
            if is_builtin || is_custom {
                let model = if canonical == "anthropic" {
                    resolve_model_alias(rest_trim)
                } else {
                    rest_trim.to_string()
                };
                return (canonical, model);
            }
        }
    }

    if let Some((prefix, rest)) = trimmed.split_once('/') {
        let prefix_trim = prefix.trim();
        let rest_trim = rest.trim();
        if !prefix_trim.is_empty() && !rest_trim.is_empty() {
            let canonical = canonical_provider_id(prefix_trim);
            let is_builtin = builtin_provider(&canonical).is_some();
            let is_custom = custom_provider_ids.contains(&canonical)
                || custom_provider_ids.contains(prefix_trim);

            if is_builtin || is_custom {
                let model = if canonical == "anthropic" {
                    resolve_model_alias(rest_trim)
                } else {
                    rest_trim.to_string()
                };
                return (canonical, model);
            }

            if let Some(dp) = default_provider.and_then(non_empty_trimmed) {
                let dp_canon = canonical_provider_id(&dp);
                if matches!(dp_canon.as_str(), "openrouter" | "together" | "fireworks") {
                    return (dp_canon, trimmed.to_string());
                }
            }

            return (canonical, rest_trim.to_string());
        }
    }

    if let Some(dp) = default_provider.and_then(non_empty_trimmed) {
        let dp_canon = canonical_provider_id(&dp);
        let model = if dp_canon == "anthropic" {
            resolve_model_alias(trimmed)
        } else {
            trimmed.to_string()
        };
        return (dp_canon, model);
    }

    let inferred = infer_provider_from_model(trimmed);
    let model = if inferred == "anthropic" {
        resolve_model_alias(trimmed)
    } else {
        trimmed.to_string()
    };
    (inferred.to_string(), model)
}

fn infer_provider_from_model(model: &str) -> &'static str {
    let lower = model.to_ascii_lowercase();
    if lower.starts_with("claude-") {
        "anthropic"
    } else if lower.starts_with("gpt-")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
    {
        "openai"
    } else if lower.starts_with("gemini-") {
        "gemini"
    } else if lower.starts_with("deepseek-") {
        "deepseek"
    } else if lower.starts_with("grok-") {
        "xai"
    } else if lower.starts_with("mistral-")
        || lower.starts_with("codestral-")
        || lower.starts_with("devstral-")
    {
        "mistral"
    } else {
        "anthropic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_model_spec_handles_aliases_and_providers() {
        assert_eq!(
            parse_model_spec("opus", None),
            ("anthropic".into(), "claude-opus-4-6".into())
        );
        assert_eq!(
            parse_model_spec("sonnet", Some("openrouter")),
            ("anthropic".into(), "claude-sonnet-4-6".into())
        );
        assert_eq!(
            parse_model_spec("haiku", Some("openai")),
            ("anthropic".into(), "claude-haiku-4-5-20251001".into())
        );
        assert_eq!(
            parse_model_spec("fable", None),
            ("anthropic".into(), "claude-opus-4-6".into())
        );
        assert_eq!(
            parse_model_spec("anthropic/sonnet", None),
            ("anthropic".into(), "claude-sonnet-4-6".into())
        );
        assert_eq!(
            parse_model_spec("openai/gpt-5", None),
            ("openai".into(), "gpt-5".into())
        );
        assert_eq!(
            parse_model_spec("openrouter/anthropic/claude-sonnet-4", None),
            ("openrouter".into(), "anthropic/claude-sonnet-4".into())
        );
        assert_eq!(
            parse_model_spec("ollama/qwen3-coder", None),
            ("ollama".into(), "qwen3-coder".into())
        );
        assert_eq!(
            parse_model_spec("gemini/gemini-2.5-pro", None),
            ("gemini".into(), "gemini-2.5-pro".into())
        );
        assert_eq!(
            parse_model_spec("deepseek/deepseek-reasoner", None),
            ("deepseek".into(), "deepseek-reasoner".into())
        );
        assert_eq!(
            parse_model_spec("groq/llama-3.3-70b-versatile", None),
            ("groq".into(), "llama-3.3-70b-versatile".into())
        );
        assert_eq!(
            parse_model_spec("google/gemini-2.5-flash", None),
            ("gemini".into(), "gemini-2.5-flash".into())
        );
        assert_eq!(
            parse_model_spec("gpt-5", None),
            ("openai".into(), "gpt-5".into())
        );
        assert_eq!(
            parse_model_spec("meta-llama/Llama-3.3-70B-Instruct-Turbo", Some("together")),
            (
                "together".into(),
                "meta-llama/Llama-3.3-70B-Instruct-Turbo".into()
            )
        );
        assert_eq!(
            parse_model_spec("myproxy/custom-model", Some("openai")),
            ("myproxy".into(), "custom-model".into())
        );
    }

    #[test]
    fn parse_model_spec_handles_colon_syntax_and_aliases() {
        assert_eq!(
            parse_model_spec("ant:opus", None),
            ("anthropic".into(), "claude-opus-4-6".into())
        );
        assert_eq!(
            parse_model_spec("anthropic:sonnet", None),
            ("anthropic".into(), "claude-sonnet-4-6".into())
        );
        assert_eq!(
            parse_model_spec("ollama:qwen3-coder", None),
            ("ollama".into(), "qwen3-coder".into())
        );
        assert_eq!(
            parse_model_spec("ollama:qwen2.5-coder:7b", None),
            ("ollama".into(), "qwen2.5-coder:7b".into())
        );
        assert_eq!(
            parse_model_spec("qwen2.5-coder:7b", Some("ollama")),
            ("ollama".into(), "qwen2.5-coder:7b".into())
        );
        assert_eq!(
            parse_model_spec("hf:gemma", None),
            ("huggingface".into(), "gemma".into())
        );
        assert_eq!(
            parse_model_spec("hf:google/gemma-3-4b-it", None),
            ("huggingface".into(), "google/gemma-3-4b-it".into())
        );
        assert_eq!(
            parse_model_spec("oai:gpt-5", None),
            ("openai".into(), "gpt-5".into())
        );
        assert_eq!(
            parse_model_spec("or:anthropic/claude-sonnet-4", None),
            ("openrouter".into(), "anthropic/claude-sonnet-4".into())
        );
        assert_eq!(
            parse_model_spec("gem:2.5-pro", None),
            ("gemini".into(), "2.5-pro".into())
        );
        assert_eq!(
            parse_model_spec("ds:deepseek-chat", None),
            ("deepseek".into(), "deepseek-chat".into())
        );
        assert_eq!(
            parse_model_spec("fw:accounts/fireworks/models/deepseek-r1", None),
            (
                "fireworks".into(),
                "accounts/fireworks/models/deepseek-r1".into()
            )
        );
        assert_eq!(
            parse_model_spec("lms:local-model", None),
            ("lmstudio".into(), "local-model".into())
        );
        assert_eq!(
            parse_model_spec("local:gemma", None),
            ("huggingface".into(), "gemma".into())
        );

        let mut custom = HashSet::new();
        custom.insert("mygw".to_string());
        assert_eq!(
            parse_model_spec_with_custom("mygw:custom-model:latest", None, &custom),
            ("mygw".into(), "custom-model:latest".into())
        );
    }

    #[test]
    fn canonical_provider_id_maps_short_aliases() {
        assert_eq!(canonical_provider_id("ant"), "anthropic");
        assert_eq!(canonical_provider_id("claude"), "anthropic");
        assert_eq!(canonical_provider_id("oai"), "openai");
        assert_eq!(canonical_provider_id("or"), "openrouter");
        assert_eq!(canonical_provider_id("gem"), "gemini");
        assert_eq!(canonical_provider_id("google"), "gemini");
        assert_eq!(canonical_provider_id("ds"), "deepseek");
        assert_eq!(canonical_provider_id("fw"), "fireworks");
        assert_eq!(canonical_provider_id("lms"), "lmstudio");
        assert_eq!(canonical_provider_id("lm-studio"), "lmstudio");
        assert_eq!(canonical_provider_id("hf"), "huggingface");
        assert_eq!(canonical_provider_id("hugging-face"), "huggingface");
        assert_eq!(canonical_provider_id("local"), "huggingface");
        assert_eq!(canonical_provider_id("ollama"), "ollama");
        assert_eq!(
            builtin_provider("hf").map(|d| d.kind),
            Some(ProviderKind::HuggingFace)
        );
    }

    #[test]
    fn opencode_json_parsing_extracts_options_and_models() {
        let val = serde_json::json!({
            "provider": {
                "my-openai": {
                    "npm": "@ai-sdk/openai-compatible",
                    "options": {
                        "baseURL": "https://proxy.example.com/v1",
                        "apiKey": "{env:MY_PROXY_KEY}",
                        "headers": { "X-Team": "core" }
                    },
                    "models": {
                        "coder-v1": { "name": "Coder V1" },
                        "fast-v1": { "name": "Fast V1" }
                    }
                }
            }
        });
        let parsed = ProvidersFile::parse_opencode_json(&val);
        let cfg = parsed.get("my-openai").expect("provider present");
        assert_eq!(cfg.kind, Some(ProviderKind::Custom));
        assert_eq!(
            cfg.base_url.as_deref(),
            Some("https://proxy.example.com/v1")
        );
        assert_eq!(cfg.api_key_env.as_deref(), Some("MY_PROXY_KEY"));
        assert_eq!(cfg.api_key, None);
        assert_eq!(cfg.headers.get("X-Team").map(String::as_str), Some("core"));
        assert_eq!(cfg.models, vec!["coder-v1", "fast-v1"]);
    }
}
