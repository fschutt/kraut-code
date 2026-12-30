/// Model-specific harness tweaks modeled after best practices from Claude Code,
/// OpenCode, Cline, Aider, and Codex CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelHarnessProfile {
    pub family: &'static str,
    pub recommended_max_tokens: u32,
    pub recommended_timeout_secs: u64,
    pub default_context_window: u64,
    pub prompt_cache_hint: bool,
    pub system_prompt_tweaks: &'static str,
    pub note: &'static str,
}

/// Resolve optimal runtime defaults & prompt tuning for any `(provider, model)` pair.
pub fn profile_for_model(provider_id: &str, model_id: &str) -> ModelHarnessProfile {
    let p = provider_id.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();

    if p == "anthropic"
        || m.contains("claude")
        || matches!(m.as_str(), "opus" | "sonnet" | "haiku" | "fable")
    {
        return ModelHarnessProfile {
            family: "claude",
            recommended_max_tokens: 16_384,
            recommended_timeout_secs: 180,
            default_context_window: 200_000,
            prompt_cache_hint: true,
            system_prompt_tweaks: "Prefer targeted, minimal edits. Batch independent read-only tool calls in parallel when helpful.",
            note: "Ephemeral prompt caching enabled; XML-friendly structure.",
        };
    }

    if m.starts_with("o3") || m.contains("/o3") || m.contains("o4-mini") || m.contains("gpt-5") {
        return ModelHarnessProfile {
            family: "gpt-reasoning",
            recommended_max_tokens: 24_576,
            recommended_timeout_secs: 300,
            default_context_window: 400_000,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Keep plans concise and execute tool calls directly without verbose chain-of-thought narration.",
            note: "Extended timeout & lean prompt for built-in reasoning models.",
        };
    }

    if p == "gemini" || m.contains("gemini") {
        return ModelHarnessProfile {
            family: "gemini",
            recommended_max_tokens: 16_384,
            recommended_timeout_secs: 180,
            default_context_window: 1_048_576,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Ground claims in tool output. Do not echo large unchanged files verbatim.",
            note: "1M+ context window; implicit caching.",
        };
    }

    if m.contains("glm") || m.contains("abliterated-model-large-v2") {
        return ModelHarnessProfile {
            family: "glm",
            recommended_max_tokens: 16_384,
            recommended_timeout_secs: 240,
            default_context_window: 131_072,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Emit exact JSON tool arguments matching the schema. Keep edits focused and verify with tests.",
            note: "Supports native glm47 <arg_key>/<arg_value> raw tag fallback.",
        };
    }

    if m.contains("deepseek-r1") || m.contains("deepseek-reasoner") {
        return ModelHarnessProfile {
            family: "deepseek-reasoning",
            recommended_max_tokens: 24_576,
            recommended_timeout_secs: 300,
            default_context_window: 128_000,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Complete internal reasoning cleanly before outputting concise final edits or tool calls.",
            note: "Higher max_tokens & timeout to prevent <think> truncation.",
        };
    }

    if m.contains("qwen") {
        return ModelHarnessProfile {
            family: "qwen",
            recommended_max_tokens: 12_288,
            recommended_timeout_secs: 180,
            default_context_window: 131_072,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Emit valid JSON arguments for every tool call and stop immediately after the action completes.",
            note: "Strict role/stop-token stripping enabled for Qwen chat templates.",
        };
    }

    if m.contains("gemma") {
        return ModelHarnessProfile {
            family: "gemma",
            recommended_max_tokens: 8_192,
            recommended_timeout_secs: 180,
            default_context_window: 32_768,
            prompt_cache_hint: false,
            system_prompt_tweaks: "Prefer one clear tool call per step and keep responses concise and concrete.",
            note: "Parses <thought> and Gemma call:Tool{...} raw syntax automatically.",
        };
    }

    ModelHarnessProfile {
        family: "generic",
        recommended_max_tokens: 8_192,
        recommended_timeout_secs: 180,
        default_context_window: if matches!(p.as_str(), "ollama" | "lmstudio" | "huggingface") {
            32_768
        } else {
            128_000
        },
        prompt_cache_hint: false,
        system_prompt_tweaks: "",
        note: "Standard OpenAI-compatible harness profile.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_family_specific_tweaks() {
        let claude = profile_for_model("anthropic", "claude-opus-4-6");
        assert_eq!(claude.family, "claude");
        assert!(claude.prompt_cache_hint);

        let ds = profile_for_model("deepseek", "deepseek-reasoner");
        assert!(ds.recommended_max_tokens >= 24_576);
        assert!(ds.recommended_timeout_secs >= 300);

        let glm = profile_for_model("venice", "abliteration-abliterated-model-large-v2");
        assert_eq!(glm.family, "glm");
        assert_eq!(glm.default_context_window, 131_072);

        let gemma = profile_for_model("huggingface", "mlx-community/gemma-3-4b-it-4bit");
        assert_eq!(gemma.family, "gemma");
        assert_eq!(gemma.default_context_window, 32_768);
    }
}
