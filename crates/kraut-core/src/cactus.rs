use crate::auto_router::{TaskComplexity, classify_task};
use kraut_config::EffortLevel;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Deserialize)]
struct CactusRawVerdict {
    complexity: String,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    confidence: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifierVerdict {
    pub complexity: TaskComplexity,
    pub effort: EffortLevel,
    /// `"cactus"` when produced by Cactus Compute Needle, or `"heuristic-fallback"` otherwise.
    pub source: &'static str,
    pub note: String,
}

/// Locate a local Cactus Compute classifier runtime if installed:
/// 1. `~/.kraut/runtime/cactus/cactus-classify` (native binary / FFI shim)
/// 2. `cactus-classify` on `PATH`
/// 3. `~/.kraut/runtime/venv/bin/python` when `cactus` package is present
pub fn find_cactus_binary() -> Option<PathBuf> {
    if let Some(home) = dirs::home_dir() {
        let local = home
            .join(".kraut")
            .join("runtime")
            .join("cactus")
            .join("cactus-classify");
        if local.is_file() {
            return Some(local);
        }
    }
    if let Ok(out) = std::process::Command::new("which")
        .arg("cactus-classify")
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

/// Primary task classifier used by `auto` routing:
/// 1. Tries **Cactus Compute** (ultra-lightweight on-device Needle classifier) by default.
/// 2. Falls back instantaneously to the deterministic heuristic classifier if Cactus is
///    missing, slow (>1.5s), or returns malformed JSON.
/// 3. Always enforces the **security/review safety floor**: if either Cactus OR the manual
///    safety check detects a security/audit/auth/crypto/review task, we ALWAYS route to
///    `TaskComplexity::SecurityOrReview` with `EffortLevel::XHigh`.
pub async fn classify_prompt_default(prompt: &str) -> ClassifierVerdict {
    let heuristic = classify_task(prompt);
    let heuristic_effort = default_effort_for(heuristic);

    if let Some(bin) = find_cactus_binary()
        && let Some(verdict) = run_cactus_binary(&bin, prompt).await
    {
        // Safety floor: never let a tiny classifier downgrade security/review tasks.
        if heuristic == TaskComplexity::SecurityOrReview
            && verdict.complexity != TaskComplexity::SecurityOrReview
        {
            return ClassifierVerdict {
                complexity: TaskComplexity::SecurityOrReview,
                effort: EffortLevel::XHigh,
                source: "heuristic-safety-floor",
                note: "safety floor overrode Cactus verdict for security/review task".to_string(),
            };
        }
        return verdict;
    }

    // Consult optional local Kev-0.6B/0.8B decision model for security/complexity check.
    if let Some(p_complex) = crate::decision::ask_kev_binary(
        prompt,
        "Does this coding request require deep architectural reasoning or a security review?",
    )
    .await
    {
        let tier = if heuristic == TaskComplexity::SecurityOrReview {
            TaskComplexity::SecurityOrReview
        } else if p_complex >= 0.72 {
            TaskComplexity::Complex
        } else if p_complex >= 0.35 {
            TaskComplexity::Medium
        } else {
            TaskComplexity::Simple
        };
        return ClassifierVerdict {
            complexity: tier,
            effort: default_effort_for(tier),
            source: "kev",
            note: format!("Kev decision model p={p_complex:.2}"),
        };
    }

    // Apply learned local routing profile from past `.jsonl` retro scans (never downgrades security).
    if heuristic != TaskComplexity::SecurityOrReview
        && let Some(profile) = crate::decision::RoutingProfile::load_default()
        && let Some((learned, reason)) = profile.suggest_complexity(prompt)
    {
        return ClassifierVerdict {
            complexity: learned,
            effort: default_effort_for(learned),
            source: "jsonl-profile",
            note: reason,
        };
    }

    ClassifierVerdict {
        complexity: heuristic,
        effort: heuristic_effort,
        source: "heuristic-fallback",
        note: "Cactus/Kev classifier not installed; using deterministic fallback".to_string(),
    }
}

async fn run_cactus_binary(bin: &PathBuf, prompt: &str) -> Option<ClassifierVerdict> {
    let fut = Command::new(bin)
        .arg("--json")
        .arg("--prompt")
        .arg(prompt)
        .output();
    let out = tokio::time::timeout(Duration::from_millis(1_500), fut)
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_cactus_verdict_json(text.trim())
}

pub fn parse_cactus_verdict_json(raw: &str) -> Option<ClassifierVerdict> {
    let parsed: CactusRawVerdict = serde_json::from_str(raw).ok()?;
    let complexity = match parsed.complexity.trim().to_ascii_lowercase().as_str() {
        "simple" | "trivial" | "easy" => TaskComplexity::Simple,
        "medium" | "moderate" | "normal" => TaskComplexity::Medium,
        "complex" | "hard" => TaskComplexity::Complex,
        "security_or_review" | "security" | "review" | "audit" => TaskComplexity::SecurityOrReview,
        _ => return None,
    };
    let effort = parsed
        .effort
        .as_deref()
        .and_then(|e| e.parse::<EffortLevel>().ok())
        .unwrap_or_else(|| default_effort_for(complexity));
    let conf_str = parsed
        .confidence
        .map(|c| format!(" (conf {:.2})", c))
        .unwrap_or_default();
    Some(ClassifierVerdict {
        complexity,
        effort,
        source: "cactus",
        note: format!("Cactus Needle classification{conf_str}"),
    })
}

fn default_effort_for(c: TaskComplexity) -> EffortLevel {
    match c {
        TaskComplexity::Simple => EffortLevel::Low,
        TaskComplexity::Medium => EffortLevel::Medium,
        TaskComplexity::Complex => EffortLevel::High,
        TaskComplexity::SecurityOrReview => EffortLevel::XHigh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cactus_json_verdict() {
        let v = parse_cactus_verdict_json(
            r#"{"complexity":"simple","effort":"low","confidence":0.96}"#,
        )
        .unwrap();
        assert_eq!(v.complexity, TaskComplexity::Simple);
        assert_eq!(v.effort, EffortLevel::Low);
        assert_eq!(v.source, "cactus");

        let sec = parse_cactus_verdict_json(r#"{"complexity":"security_or_review"}"#).unwrap();
        assert_eq!(sec.complexity, TaskComplexity::SecurityOrReview);
        assert_eq!(sec.effort, EffortLevel::XHigh);

        assert!(parse_cactus_verdict_json("not json").is_none());
    }

    #[tokio::test]
    async fn default_classifier_falls_back_cleanly_and_protects_security() {
        let hello = classify_prompt_default("say hello").await;
        assert_eq!(hello.complexity, TaskComplexity::Simple);

        let sec = classify_prompt_default("review auth.rs for vulnerabilities").await;
        assert_eq!(sec.complexity, TaskComplexity::SecurityOrReview);
        assert_eq!(sec.effort, EffortLevel::XHigh);
    }
}
