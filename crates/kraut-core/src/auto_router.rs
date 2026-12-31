use kraut_config::EffortLevel;

/// Relative benchmark ranking data (0–100 scale) used by the auto-strength classifier
/// to order candidate models objectively when routing `auto:` pools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRanking {
    pub pattern: &'static str,
    pub display_name: &'static str,
    pub coding: u8,
    pub reasoning: u8,
    pub security: u8,
    pub speed: u8,
    /// Relative tier: 5 = flagship strongest, 4 = strong, 3 = balanced, 2 = fast/budget, 1 = small local.
    pub tier: u8,
}

impl ModelRanking {
    pub fn strength_score(&self) -> u16 {
        (self.coding as u16) * 2 + (self.reasoning as u16) + (self.security as u16) * 2
    }
}

pub const MODEL_RANKINGS: &[ModelRanking] = &[
    ModelRanking {
        pattern: "claude-opus",
        display_name: "Claude Opus (4.6 / 5.x)",
        coding: 96,
        reasoning: 96,
        security: 97,
        speed: 55,
        tier: 5,
    },
    ModelRanking {
        pattern: "opus",
        display_name: "Claude Opus alias",
        coding: 96,
        reasoning: 96,
        security: 97,
        speed: 55,
        tier: 5,
    },
    ModelRanking {
        pattern: "fable",
        display_name: "Claude Fable alias",
        coding: 97,
        reasoning: 97,
        security: 97,
        speed: 50,
        tier: 5,
    },
    ModelRanking {
        pattern: "gpt-5",
        display_name: "GPT-5",
        coding: 94,
        reasoning: 95,
        security: 93,
        speed: 62,
        tier: 5,
    },
    ModelRanking {
        pattern: "o3",
        display_name: "OpenAI o3",
        coding: 92,
        reasoning: 96,
        security: 92,
        speed: 45,
        tier: 5,
    },
    ModelRanking {
        pattern: "claude-sonnet",
        display_name: "Claude Sonnet (4.6 / 5.x)",
        coding: 92,
        reasoning: 90,
        security: 90,
        speed: 78,
        tier: 4,
    },
    ModelRanking {
        pattern: "sonnet",
        display_name: "Claude Sonnet alias",
        coding: 92,
        reasoning: 90,
        security: 90,
        speed: 78,
        tier: 4,
    },
    ModelRanking {
        pattern: "gemini-2.5-pro",
        display_name: "Gemini 2.5 Pro",
        coding: 90,
        reasoning: 91,
        security: 88,
        speed: 72,
        tier: 4,
    },
    ModelRanking {
        pattern: "glm-5-3",
        display_name: "GLM 5.3",
        coding: 88,
        reasoning: 88,
        security: 85,
        speed: 76,
        tier: 4,
    },
    ModelRanking {
        pattern: "glm-5.3",
        display_name: "GLM 5.3",
        coding: 88,
        reasoning: 88,
        security: 85,
        speed: 76,
        tier: 4,
    },
    ModelRanking {
        pattern: "abliterated-model-large-v2",
        display_name: "Abliterated Large V2 (GLM 5.3)",
        coding: 87,
        reasoning: 87,
        security: 84,
        speed: 75,
        tier: 4,
    },
    ModelRanking {
        pattern: "deepseek-r1",
        display_name: "DeepSeek R1 / Reasoner",
        coding: 86,
        reasoning: 91,
        security: 82,
        speed: 65,
        tier: 4,
    },
    ModelRanking {
        pattern: "deepseek-reasoner",
        display_name: "DeepSeek Reasoner",
        coding: 86,
        reasoning: 91,
        security: 82,
        speed: 65,
        tier: 4,
    },
    ModelRanking {
        pattern: "qwen3-coder",
        display_name: "Qwen3-Coder",
        coding: 85,
        reasoning: 81,
        security: 78,
        speed: 82,
        tier: 3,
    },
    ModelRanking {
        pattern: "gpt-4.1",
        display_name: "GPT-4.1",
        coding: 84,
        reasoning: 82,
        security: 82,
        speed: 80,
        tier: 3,
    },
    ModelRanking {
        pattern: "o4-mini",
        display_name: "OpenAI o4-mini",
        coding: 83,
        reasoning: 86,
        security: 80,
        speed: 82,
        tier: 3,
    },
    ModelRanking {
        pattern: "codestral",
        display_name: "Codestral",
        coding: 79,
        reasoning: 74,
        security: 72,
        speed: 90,
        tier: 3,
    },
    ModelRanking {
        pattern: "gemini-2.5-flash",
        display_name: "Gemini 2.5 Flash",
        coding: 78,
        reasoning: 77,
        security: 72,
        speed: 94,
        tier: 2,
    },
    ModelRanking {
        pattern: "claude-haiku",
        display_name: "Claude Haiku 4.5",
        coding: 76,
        reasoning: 74,
        security: 72,
        speed: 95,
        tier: 2,
    },
    ModelRanking {
        pattern: "haiku",
        display_name: "Claude Haiku alias",
        coding: 76,
        reasoning: 74,
        security: 72,
        speed: 95,
        tier: 2,
    },
    ModelRanking {
        pattern: "glm-5-3-flash",
        display_name: "GLM 5.3 Flash",
        coding: 74,
        reasoning: 72,
        security: 68,
        speed: 94,
        tier: 2,
    },
    ModelRanking {
        pattern: "llama-3.3-70b",
        display_name: "Llama 3.3 70B",
        coding: 74,
        reasoning: 73,
        security: 70,
        speed: 88,
        tier: 2,
    },
    ModelRanking {
        pattern: "devstral",
        display_name: "Devstral Small",
        coding: 72,
        reasoning: 68,
        security: 64,
        speed: 92,
        tier: 2,
    },
    ModelRanking {
        pattern: "deepseek-r1-distill",
        display_name: "DeepSeek R1 Distill (local)",
        coding: 70,
        reasoning: 76,
        security: 64,
        speed: 82,
        tier: 2,
    },
    ModelRanking {
        pattern: "qwen2.5-coder",
        display_name: "Qwen 2.5 Coder (local)",
        coding: 75,
        reasoning: 70,
        security: 64,
        speed: 88,
        tier: 2,
    },
    ModelRanking {
        pattern: "qwen3-8b",
        display_name: "Qwen 3 8B (local)",
        coding: 68,
        reasoning: 70,
        security: 60,
        speed: 90,
        tier: 2,
    },
    ModelRanking {
        pattern: "qwen3",
        display_name: "Qwen 3 (local)",
        coding: 72,
        reasoning: 73,
        security: 64,
        speed: 86,
        tier: 2,
    },
    ModelRanking {
        pattern: "phi-4",
        display_name: "Phi-4 (local)",
        coding: 69,
        reasoning: 71,
        security: 62,
        speed: 92,
        tier: 1,
    },
    ModelRanking {
        pattern: "hermes",
        display_name: "Hermes (local)",
        coding: 66,
        reasoning: 66,
        security: 58,
        speed: 88,
        tier: 1,
    },
    ModelRanking {
        pattern: "mistral-7b",
        display_name: "Mistral 7B (local)",
        coding: 60,
        reasoning: 60,
        security: 54,
        speed: 93,
        tier: 1,
    },
    ModelRanking {
        pattern: "llama3.2",
        display_name: "Llama 3.2 3B (local)",
        coding: 56,
        reasoning: 56,
        security: 50,
        speed: 96,
        tier: 1,
    },
    ModelRanking {
        pattern: "llama3.1",
        display_name: "Llama 3.1 8B (local)",
        coding: 63,
        reasoning: 62,
        security: 55,
        speed: 92,
        tier: 1,
    },
    ModelRanking {
        pattern: "gemma",
        display_name: "Gemma 3 (local)",
        coding: 60,
        reasoning: 60,
        security: 56,
        speed: 90,
        tier: 1,
    },
];

pub fn rank_model(model_id: &str) -> ModelRanking {
    let m = model_id.to_ascii_lowercase();
    for entry in MODEL_RANKINGS {
        if m.contains(entry.pattern) {
            return *entry;
        }
    }
    ModelRanking {
        pattern: "unknown",
        display_name: "Unknown / Custom",
        coding: 70,
        reasoning: 70,
        security: 65,
        speed: 75,
        tier: 3,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskComplexity {
    Simple,
    Medium,
    Complex,
    SecurityOrReview,
}

impl std::fmt::Display for TaskComplexity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Simple => f.write_str("simple"),
            Self::Medium => f.write_str("medium"),
            Self::Complex => f.write_str("complex"),
            Self::SecurityOrReview => f.write_str("security/review"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRouteDecision {
    pub chosen_spec: String,
    pub complexity: TaskComplexity,
    pub effort: EffortLevel,
    pub reason: String,
}

/// Returns true when the user requested `--model auto` (pick from every accessible provider/model).
pub fn is_auto_all(raw: &str) -> bool {
    raw.trim().eq_ignore_ascii_case("auto")
}

/// Returns true when a model spec points at a free local runtime (`ollama:`, `lmstudio:`, `hf:`).
pub fn is_local_spec(spec: &str) -> bool {
    let s = spec.trim().to_ascii_lowercase();
    s.starts_with("ollama:")
        || s.starts_with("ollama/")
        || s.starts_with("lmstudio:")
        || s.starts_with("lms:")
        || s.starts_with("huggingface:")
        || s.starts_with("hf:")
        || s.starts_with("local:")
}

/// Quickly query local Ollama (`/api/tags`) with a short timeout to discover
/// which models are *actually* pulled on this machine (returns empty if Ollama isn't running).
pub async fn detect_ollama_installed_models() -> Vec<String> {
    crate::ensure_tls_provider();
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_millis(400))
        .build()
    else {
        return Vec::new();
    };
    let Ok(resp) = client.get("http://127.0.0.1:11434/api/tags").send().await else {
        return Vec::new();
    };
    let Ok(val) = resp.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    val.get("models")
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("name").and_then(serde_json::Value::as_str))
                .map(|n| format!("ollama:{n}"))
                .collect()
        })
        .unwrap_or_default()
}

/// Build an automatic candidate pool from every configured cloud provider
/// plus actually-available local models (Ollama tags and/or running managed HF server).
pub fn build_accessible_pool(
    providers: &[crate::providers::ProviderInfo],
    ollama_installed: &[String],
    running_hf_model: Option<&str>,
) -> Vec<String> {
    let mut pool = Vec::new();

    for m in ollama_installed {
        pool.push(m.clone());
    }
    if let Some(hf_m) = running_hf_model {
        pool.push(format!("hf:{hf_m}"));
    }

    for p in providers {
        if !p.configured {
            continue;
        }
        // Skip un-verified placeholder local models unless actually running/installed above.
        if matches!(p.id.as_str(), "ollama" | "lmstudio" | "huggingface") {
            continue;
        }
        for m in &p.models {
            let spec = format!("{}:{m}", p.id);
            if !pool.contains(&spec) {
                pool.push(spec);
            }
        }
    }

    pool
}

/// Parse an `auto:` model pool spec such as:
/// - `ant:auto:opus,sonnet,haiku`
/// - `auto:venice:z-ai-glm-5-3,venice:z-ai-glm-5-3-flash`
/// - `or:auto:anthropic/claude-sonnet-4,google/gemini-2.5-pro`
///
/// Returns `Some(candidates)` where each candidate is normalized with its provider prefix.
pub fn parse_auto_pool(raw: &str) -> Option<Vec<String>> {
    let trimmed = raw.trim();
    let (provider_prefix, list) = if let Some(rest) = trimmed.strip_prefix("auto:") {
        (None, rest)
    } else if let Some((prefix, rest)) = trimmed.split_once(":auto:") {
        (Some(prefix.trim()), rest)
    } else {
        return None;
    };

    let candidates: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|item| match provider_prefix {
            Some(p) if !item.contains(':') => format!("{p}:{item}"),
            _ => item.to_string(),
        })
        .collect();

    if candidates.is_empty() {
        None
    } else {
        Some(candidates)
    }
}

/// Classify task complexity conservatively.
/// Security, audit, code-review, auth/crypto, and incident tasks ALWAYS force
/// `TaskComplexity::SecurityOrReview` so the strongest candidate is selected.
pub fn classify_task(prompt: &str) -> TaskComplexity {
    let lower = prompt.to_ascii_lowercase();

    let security_or_review_terms = [
        "security",
        "vulnerab",
        "exploit",
        "cve",
        "injection",
        "xss",
        "csrf",
        "ssrf",
        "auth",
        "oauth",
        "jwt",
        "crypto",
        "encryption",
        "secret",
        "permission",
        "review",
        "audit",
        "code review",
        "pr review",
        "pentest",
        "sandbox",
        "threat",
    ];
    if security_or_review_terms.iter().any(|t| lower.contains(t)) {
        return TaskComplexity::SecurityOrReview;
    }

    let complex_terms = [
        "architect",
        "refactor",
        "redesign",
        "migration",
        "deadlock",
        "race condition",
        "concurrency",
        "memory leak",
        "borrow checker",
        "lifetime",
        "performance",
        "benchmark",
        "end-to-end",
        "cross-cutting",
        "state machine",
        "protocol",
        "compiler",
        "algorithm",
        "root cause",
        "stack trace",
        "panic",
    ];
    let complex_hits = complex_terms.iter().filter(|t| lower.contains(*t)).count();
    let word_count = prompt.split_whitespace().count();
    if complex_hits >= 1 || word_count >= 120 || prompt.contains("```") && word_count >= 40 {
        return TaskComplexity::Complex;
    }

    let simple_terms = [
        "typo",
        "rename",
        "format",
        "comment",
        "docstring",
        "summarize",
        "list files",
        "what is",
        "explain briefly",
        "one-liner",
    ];
    if word_count <= 20 && simple_terms.iter().any(|t| lower.contains(t)) {
        return TaskComplexity::Simple;
    }

    if word_count <= 12 {
        TaskComplexity::Simple
    } else {
        TaskComplexity::Medium
    }
}

/// Select the best model and recommended reasoning effort using an already-computed
/// `TaskComplexity` and `EffortLevel` (e.g. from Cactus Compute + safety floor).
pub fn select_from_pool_with_complexity(
    candidates: &[String],
    complexity: TaskComplexity,
    override_effort: Option<EffortLevel>,
    source_note: &str,
) -> AutoRouteDecision {
    let mut ranked: Vec<(&String, ModelRanking)> =
        candidates.iter().map(|c| (c, rank_model(c))).collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.1.strength_score()));

    let Some(&(strongest_spec, strongest_rank)) = ranked.first() else {
        let fallback_spec = "anthropic:sonnet".to_string();
        return AutoRouteDecision {
            chosen_spec: fallback_spec,
            complexity,
            effort: override_effort.unwrap_or(EffortLevel::Medium),
            reason: format!("empty candidate pool; fell back to default [{source_note}]"),
        };
    };
    let weakest = ranked
        .last()
        .copied()
        .unwrap_or((strongest_spec, strongest_rank));

    let (chosen, default_effort, reason) = match complexity {
        TaskComplexity::SecurityOrReview => (
            strongest_spec.clone(),
            EffortLevel::XHigh,
            format!(
                "forced strongest model ({}) for security/review task [{source_note}]",
                strongest_rank.display_name
            ),
        ),
        TaskComplexity::Complex => (
            strongest_spec.clone(),
            EffortLevel::High,
            format!(
                "selected strongest model ({}) for complex task [{source_note}]",
                strongest_rank.display_name
            ),
        ),
        TaskComplexity::Medium => {
            let pick = if ranked.len() >= 3 {
                ranked
                    .get(1)
                    .copied()
                    .unwrap_or((strongest_spec, strongest_rank))
            } else {
                (strongest_spec, strongest_rank)
            };
            (
                pick.0.clone(),
                EffortLevel::Medium,
                format!(
                    "selected balanced model ({}) for medium task [{source_note}]",
                    pick.1.display_name
                ),
            )
        }
        TaskComplexity::Simple => {
            let local_pick = ranked
                .iter()
                .filter(|(spec, _)| is_local_spec(spec))
                .max_by_key(|(_, r)| r.speed);
            let pick = local_pick.copied().unwrap_or(weakest);
            let label = if is_local_spec(pick.0) {
                "free local model"
            } else {
                "fast/light model"
            };
            (
                pick.0.clone(),
                EffortLevel::Low,
                format!(
                    "selected {label} ({}) for simple task [{source_note}]",
                    pick.1.display_name
                ),
            )
        }
    };

    AutoRouteDecision {
        chosen_spec: chosen,
        complexity,
        effort: if complexity == TaskComplexity::SecurityOrReview {
            EffortLevel::XHigh
        } else {
            override_effort.unwrap_or(default_effort)
        },
        reason,
    }
}

/// Async default selector: runs **Cactus Compute** first (with deterministic safety floor
/// and instant fallback if Cactus isn't installed).
pub async fn select_from_pool_async(candidates: &[String], prompt: &str) -> AutoRouteDecision {
    let verdict = crate::cactus::classify_prompt_default(prompt).await;
    select_from_pool_with_complexity(
        candidates,
        verdict.complexity,
        Some(verdict.effort),
        verdict.source,
    )
}

/// Select the best model and recommended reasoning effort from an `auto:` pool
/// based on the benchmark ranking table and task complexity.
pub fn select_from_pool(candidates: &[String], prompt: &str) -> AutoRouteDecision {
    let complexity = classify_task(prompt);
    select_from_pool_with_complexity(candidates, complexity, None, "heuristic")
}

pub fn format_rankings_table() -> String {
    let mut rows: Vec<&ModelRanking> = MODEL_RANKINGS
        .iter()
        .filter(|r| {
            !matches!(
                r.pattern,
                "opus" | "sonnet" | "haiku" | "fable" | "glm-5.3" | "deepseek-reasoner"
            )
        })
        .collect();
    rows.sort_by_key(|a| std::cmp::Reverse(a.strength_score()));

    let mut out = format!(
        "  {:<32} {:>6} {:>6} {:>6} {:>6} {:>5}\n",
        "MODEL FAMILY", "CODE", "REAS", "SEC", "SPD", "TIER"
    );
    for r in rows {
        out.push_str(&format!(
            "  {:<32} {:>6} {:>6} {:>6} {:>6} {:>5}\n",
            r.display_name, r.coding, r.reasoning, r.security, r.speed, r.tier
        ));
    }
    out.push_str("\nUsage: kraut --model ant:auto:opus,sonnet,haiku\n");
    out.push_str(
        "Rule:  Security, audit, auth, crypto & review tasks ALWAYS pick the strongest model.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_auto_pools() {
        assert_eq!(
            parse_auto_pool("ant:auto:opus,sonnet,haiku"),
            Some(vec![
                "ant:opus".into(),
                "ant:sonnet".into(),
                "ant:haiku".into()
            ])
        );
        assert_eq!(
            parse_auto_pool("auto:venice:z-ai-glm-5-3,venice:z-ai-glm-5-3-flash"),
            Some(vec![
                "venice:z-ai-glm-5-3".into(),
                "venice:z-ai-glm-5-3-flash".into()
            ])
        );
        assert_eq!(parse_auto_pool("ant:opus"), None);
    }

    #[test]
    fn security_and_review_always_pick_strongest() {
        let pool = vec!["ant:haiku".into(), "ant:sonnet".into(), "ant:opus".into()];
        let d1 = select_from_pool(&pool, "do a security review of auth.rs");
        assert_eq!(d1.complexity, TaskComplexity::SecurityOrReview);
        assert_eq!(d1.chosen_spec, "ant:opus");
        assert_eq!(d1.effort, EffortLevel::XHigh);

        let d2 = select_from_pool(&pool, "audit jwt handling for vulnerabilities");
        assert_eq!(d2.chosen_spec, "ant:opus");
    }

    #[test]
    fn bare_auto_picks_free_local_for_hello_and_opus_for_security() {
        let pool = vec![
            "anthropic:claude-opus-4-6".into(),
            "anthropic:claude-sonnet-4-6".into(),
            "anthropic:claude-haiku-4-5-20251001".into(),
            "ollama:gemma3:4b".into(),
        ];
        let hello = select_from_pool(&pool, "say hello");
        assert_eq!(hello.complexity, TaskComplexity::Simple);
        assert_eq!(hello.chosen_spec, "ollama:gemma3:4b");
        assert_eq!(hello.effort, EffortLevel::Low);

        let sec = select_from_pool(&pool, "review auth.rs for security vulnerabilities");
        assert_eq!(sec.complexity, TaskComplexity::SecurityOrReview);
        assert_eq!(sec.chosen_spec, "anthropic:claude-opus-4-6");
        assert_eq!(sec.effort, EffortLevel::XHigh);
    }

    #[test]
    fn simple_and_medium_route_appropriately() {
        let pool = vec!["ant:opus".into(), "ant:sonnet".into(), "ant:haiku".into()];
        let simple = select_from_pool(&pool, "fix typo in README");
        assert_eq!(simple.chosen_spec, "ant:haiku");
        assert_eq!(simple.effort, EffortLevel::Low);

        let medium = select_from_pool(
            &pool,
            "Please add a helper function that formats dates in ISO 8601 and handles UTC offsets cleanly in utils.rs without touching other files.",
        );
        assert_eq!(medium.complexity, TaskComplexity::Medium);
        assert_eq!(medium.chosen_spec, "ant:sonnet");
        assert_eq!(medium.effort, EffortLevel::Medium);
    }
}
