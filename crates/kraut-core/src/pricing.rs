use crate::types::Usage;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPricing {
    /// USD per 1,000,000 input tokens.
    pub input_per_m: f64,
    /// USD per 1,000,000 output tokens.
    pub output_per_m: f64,
    /// USD per 1,000,000 cached input read tokens.
    pub cache_read_per_m: f64,
    /// USD per 1,000,000 cached input write tokens.
    pub cache_write_per_m: f64,
    /// Default context window in tokens.
    pub context_window: u64,
    /// Default max output tokens.
    pub max_output: u64,
    /// True when the entry is a heuristic fallback rather than an exact catalog match.
    pub estimated: bool,
}

impl ModelPricing {
    pub const fn free_local(context_window: u64, max_output: u64) -> Self {
        Self {
            input_per_m: 0.0,
            output_per_m: 0.0,
            cache_read_per_m: 0.0,
            cache_write_per_m: 0.0,
            context_window,
            max_output,
            estimated: false,
        }
    }

    pub fn calculate_cost(&self, usage: &Usage) -> f64 {
        let in_cost = (usage.input_tokens as f64 / 1_000_000.0) * self.input_per_m;
        let out_cost = (usage.output_tokens as f64 / 1_000_000.0) * self.output_per_m;
        let cr_cost = (usage.cache_read_input_tokens as f64 / 1_000_000.0) * self.cache_read_per_m;
        let cw_cost =
            (usage.cache_creation_input_tokens as f64 / 1_000_000.0) * self.cache_write_per_m;
        in_cost + out_cost + cr_cost + cw_cost
    }

    pub fn is_free(&self) -> bool {
        self.input_per_m == 0.0 && self.output_per_m == 0.0
    }

    pub fn format_short(&self) -> String {
        if self.is_free() {
            return format!("free (local) · {}k ctx", self.context_window / 1_000);
        }
        let prefix = if self.estimated { "~" } else { "" };
        format!(
            "{prefix}${:.2}/${:.2} /1M · {}k ctx",
            self.input_per_m,
            self.output_per_m,
            self.context_window / 1_000
        )
    }

    pub fn format_compact_price(&self) -> String {
        if self.is_free() {
            return "free".to_string();
        }
        let prefix = if self.estimated { "~" } else { "" };
        format!("{prefix}${:.2}/${:.2}", self.input_per_m, self.output_per_m)
    }
}

/// Look up published per-1M-token pricing and context window for a `(provider, model)` pair.
pub fn lookup_pricing(provider_id: &str, model_id: &str) -> ModelPricing {
    let p = provider_id.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();

    // Local / offline providers always cost $0.00 in API fees.
    if matches!(p.as_str(), "ollama" | "lmstudio" | "huggingface" | "local") {
        let ctx = if m.contains("qwen3-coder") {
            131_072
        } else if m.contains("gemma") || m.contains("llama") {
            32_768
        } else {
            65_536
        };
        return ModelPricing::free_local(ctx, 8_192);
    }

    // Anthropic Claude (2026 published list rates)
    if m.contains("claude-opus-4-6") || m.contains("claude-opus-4-5") || m == "opus" || m == "fable"
    {
        return ModelPricing {
            input_per_m: 5.0,
            output_per_m: 25.0,
            cache_read_per_m: 0.50,
            cache_write_per_m: 6.25,
            context_window: 200_000,
            max_output: 32_768,
            estimated: false,
        };
    }
    if m.contains("claude-opus") {
        return ModelPricing {
            input_per_m: 15.0,
            output_per_m: 75.0,
            cache_read_per_m: 1.50,
            cache_write_per_m: 18.75,
            context_window: 200_000,
            max_output: 16_384,
            estimated: true,
        };
    }
    if m.contains("claude-sonnet") || m == "sonnet" {
        return ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.30,
            cache_write_per_m: 3.75,
            context_window: 200_000,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("claude-haiku") || m == "haiku" {
        return ModelPricing {
            input_per_m: 1.0,
            output_per_m: 5.0,
            cache_read_per_m: 0.10,
            cache_write_per_m: 1.25,
            context_window: 200_000,
            max_output: 8_192,
            estimated: false,
        };
    }

    // GLM 5.3 / Abliterated Large V2 (Venice.ai / Z.ai published rates)
    if m.contains("glm-5-3-flash") || m.contains("glm-5.3-flash") {
        return ModelPricing {
            input_per_m: 0.15,
            output_per_m: 0.50,
            cache_read_per_m: 0.03,
            cache_write_per_m: 0.15,
            context_window: 131_072,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("glm-5-3") || m.contains("glm-5.3") || m.contains("abliterated-model-large-v2") {
        return ModelPricing {
            input_per_m: 1.75,
            output_per_m: 5.50,
            cache_read_per_m: 0.33,
            cache_write_per_m: 1.75,
            context_window: 131_072,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("glm-5") {
        return ModelPricing {
            input_per_m: 1.40,
            output_per_m: 4.40,
            cache_read_per_m: 0.28,
            cache_write_per_m: 1.40,
            context_window: 131_072,
            max_output: 16_384,
            estimated: true,
        };
    }
    if m.contains("glm-4.7") || m.contains("glm-4-7") {
        return ModelPricing {
            input_per_m: 0.60,
            output_per_m: 2.20,
            cache_read_per_m: 0.12,
            cache_write_per_m: 0.60,
            context_window: 131_072,
            max_output: 16_384,
            estimated: true,
        };
    }

    // OpenAI
    if m.contains("gpt-5-mini") {
        return ModelPricing {
            input_per_m: 0.25,
            output_per_m: 2.0,
            cache_read_per_m: 0.025,
            cache_write_per_m: 0.25,
            context_window: 400_000,
            max_output: 32_768,
            estimated: false,
        };
    }
    if m.contains("gpt-5") {
        return ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.125,
            cache_write_per_m: 1.25,
            context_window: 400_000,
            max_output: 32_768,
            estimated: false,
        };
    }
    if m.contains("gpt-4.1") {
        return ModelPricing {
            input_per_m: 2.0,
            output_per_m: 8.0,
            cache_read_per_m: 0.50,
            cache_write_per_m: 2.0,
            context_window: 1_047_576,
            max_output: 32_768,
            estimated: false,
        };
    }
    if m.starts_with("o3") || m.contains("/o3") {
        return ModelPricing {
            input_per_m: 2.0,
            output_per_m: 8.0,
            cache_read_per_m: 0.50,
            cache_write_per_m: 2.0,
            context_window: 200_000,
            max_output: 32_768,
            estimated: false,
        };
    }
    if m.contains("o4-mini") {
        return ModelPricing {
            input_per_m: 1.10,
            output_per_m: 4.40,
            cache_read_per_m: 0.275,
            cache_write_per_m: 1.10,
            context_window: 200_000,
            max_output: 32_768,
            estimated: false,
        };
    }

    // Google Gemini
    if m.contains("gemini-2.5-pro") {
        return ModelPricing {
            input_per_m: 1.25,
            output_per_m: 10.0,
            cache_read_per_m: 0.31,
            cache_write_per_m: 1.25,
            context_window: 1_048_576,
            max_output: 65_536,
            estimated: false,
        };
    }
    if m.contains("gemini-2.5-flash") {
        return ModelPricing {
            input_per_m: 0.30,
            output_per_m: 2.50,
            cache_read_per_m: 0.075,
            cache_write_per_m: 0.30,
            context_window: 1_048_576,
            max_output: 65_536,
            estimated: false,
        };
    }
    if m.contains("gemini-2.0-flash") {
        return ModelPricing {
            input_per_m: 0.10,
            output_per_m: 0.40,
            cache_read_per_m: 0.025,
            cache_write_per_m: 0.10,
            context_window: 1_048_576,
            max_output: 8_192,
            estimated: false,
        };
    }

    // DeepSeek
    if m.contains("deepseek-r1") || m.contains("deepseek-reasoner") {
        return ModelPricing {
            input_per_m: 0.55,
            output_per_m: 2.19,
            cache_read_per_m: 0.14,
            cache_write_per_m: 0.55,
            context_window: 128_000,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("deepseek-chat") || m.contains("deepseek-v3") {
        return ModelPricing {
            input_per_m: 0.27,
            output_per_m: 1.10,
            cache_read_per_m: 0.07,
            cache_write_per_m: 0.27,
            context_window: 128_000,
            max_output: 8_192,
            estimated: false,
        };
    }

    // Mistral / xAI / Llama
    if m.contains("codestral") {
        return ModelPricing {
            input_per_m: 0.30,
            output_per_m: 0.90,
            cache_read_per_m: 0.30,
            cache_write_per_m: 0.30,
            context_window: 256_000,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("devstral") {
        return ModelPricing {
            input_per_m: 0.10,
            output_per_m: 0.30,
            cache_read_per_m: 0.10,
            cache_write_per_m: 0.10,
            context_window: 128_000,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("mistral-large") {
        return ModelPricing {
            input_per_m: 2.0,
            output_per_m: 6.0,
            cache_read_per_m: 2.0,
            cache_write_per_m: 2.0,
            context_window: 128_000,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("grok-3-mini") {
        return ModelPricing {
            input_per_m: 0.30,
            output_per_m: 0.50,
            cache_read_per_m: 0.075,
            cache_write_per_m: 0.30,
            context_window: 131_072,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("grok-3") {
        return ModelPricing {
            input_per_m: 3.0,
            output_per_m: 15.0,
            cache_read_per_m: 0.75,
            cache_write_per_m: 3.0,
            context_window: 131_072,
            max_output: 16_384,
            estimated: false,
        };
    }
    if m.contains("llama-3.3-70b") {
        return ModelPricing {
            input_per_m: 0.59,
            output_per_m: 0.79,
            cache_read_per_m: 0.59,
            cache_write_per_m: 0.59,
            context_window: 131_072,
            max_output: 8_192,
            estimated: false,
        };
    }
    if m.contains("qwen3-coder") {
        return ModelPricing {
            input_per_m: 0.30,
            output_per_m: 1.20,
            cache_read_per_m: 0.15,
            cache_write_per_m: 0.30,
            context_window: 131_072,
            max_output: 16_384,
            estimated: true,
        };
    }

    // Heuristic fallback for unlisted commercial/custom models.
    ModelPricing {
        input_per_m: 1.0,
        output_per_m: 3.0,
        cache_read_per_m: 0.25,
        cache_write_per_m: 1.0,
        context_window: 128_000,
        max_output: 8_192,
        estimated: true,
    }
}

/// Pure-Rust BPE-approximating token estimator accounting for code punctuation,
/// whitespace, JSON density, and CJK characters (more accurate than naive `chars / 4`).
pub fn estimate_tokens(text: &str, model_id: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let m = model_id.to_ascii_lowercase();
    let mut ascii_word = 0usize;
    let mut punct_or_sym = 0usize;
    let mut newlines = 0usize;
    let mut non_ascii = 0usize;

    for ch in text.chars() {
        if ch == '\n' {
            newlines += 1;
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            ascii_word += 1;
        } else if ch.is_ascii() {
            if !ch.is_ascii_whitespace() {
                punct_or_sym += 1;
            }
        } else {
            non_ascii += 1;
        }
    }

    // GLM & Qwen tokenizers pack CJK slightly tighter than Western-centric tokenizers.
    let cjk_weight = if m.contains("glm") || m.contains("qwen") || m.contains("deepseek") {
        0.65
    } else {
        1.15
    };
    // Code symbols/JSON brackets tend to emit ~0.65 tokens per char.
    let est = (ascii_word as f64 / 4.2)
        + (punct_or_sym as f64 * 0.55)
        + (newlines as f64 * 0.6)
        + (non_ascii as f64 * cjk_weight);
    est.ceil().max(1.0) as u64
}

pub fn estimate_cost_usd(provider_id: &str, model_id: &str, usage: &Usage) -> f64 {
    lookup_pricing(provider_id, model_id).calculate_cost(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_catalog_matches_expected_rates() {
        let opus = lookup_pricing("anthropic", "claude-opus-4-6");
        assert!(!opus.estimated);
        assert_eq!(opus.input_per_m, 5.0);
        assert_eq!(opus.output_per_m, 25.0);

        let glm = lookup_pricing("venice", "abliteration-abliterated-model-large-v2");
        assert!(!glm.estimated);
        assert_eq!(glm.input_per_m, 1.75);
        assert_eq!(glm.output_per_m, 5.50);

        let flash = lookup_pricing("venice", "z-ai-glm-5-3-flash");
        assert_eq!(flash.input_per_m, 0.15);

        let local = lookup_pricing("huggingface", "mlx-community/gemma-3-4b-it-4bit");
        assert!(local.is_free());
        assert_eq!(
            local.calculate_cost(&Usage {
                input_tokens: 100_000,
                output_tokens: 10_000,
                ..Default::default()
            }),
            0.0
        );
    }

    #[test]
    fn token_estimator_handles_code_and_cjk() {
        let code = r#"fn main() { println!("hello {}", 42); }"#;
        let t_code = estimate_tokens(code, "claude-sonnet-4-6");
        assert!(t_code >= 8 && t_code <= 25, "got {t_code}");

        let cjk = "你好世界欢迎使用代码助手";
        let t_glm = estimate_tokens(cjk, "glm-5.3");
        let t_other = estimate_tokens(cjk, "gpt-4.1");
        assert!(
            t_glm < t_other,
            "expected GLM ({t_glm}) < GPT ({t_other}) for CJK"
        );
    }
}
