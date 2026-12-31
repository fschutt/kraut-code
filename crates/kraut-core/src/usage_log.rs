use crate::auto_router::{TaskComplexity, classify_task, rank_model};
use crate::pricing_cache::lookup_pricing_cached;
use crate::sessions_hub::{SessionSource, scan_all_sessions};
use crate::types::Usage;
use chrono::{DateTime, Datelike, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// A single completed turn or request recorded in the local usage journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub timestamp: DateTime<Utc>,
    pub session_id: String,
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    #[serde(default)]
    pub cost_usd: f64,
}

impl UsageRecord {
    fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cache_read_tokens)
            .saturating_add(self.cache_write_tokens)
    }
}

/// Aggregated usage totals for a provider or a `(provider, model)` pair.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelUsageTotals {
    pub provider: String,
    pub model: String,
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
}

impl ModelUsageTotals {
    fn add_record(&mut self, rec: &UsageRecord) {
        self.turns = self.turns.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(rec.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(rec.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(rec.cache_read_tokens);
        self.cache_write_tokens = self
            .cache_write_tokens
            .saturating_add(rec.cache_write_tokens);
        self.cost_usd += rec.cost_usd;
    }

    fn cache_tokens(&self) -> u64 {
        self.cache_read_tokens
            .saturating_add(self.cache_write_tokens)
    }
}

/// Summary computed across all records in the usage journal.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    pub total_turns: u64,
    pub unique_sessions: usize,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_cache_write_tokens: u64,
    pub total_cost_usd: f64,
    pub today_cost_usd: f64,
    pub today_tokens: u64,
    pub last_7d_cost_usd: f64,
    pub last_7d_tokens: u64,
    #[serde(default)]
    pub this_month_cost_usd: f64,
    #[serde(default)]
    pub this_month_tokens: u64,
    pub by_provider: Vec<ModelUsageTotals>,
    pub by_model: Vec<ModelUsageTotals>,
}

/// A single deterministic retro cost-optimization finding derived from a JSONL session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetroFinding {
    pub session_id: String,
    pub source: String,
    pub prompt_preview: String,
    pub complexity: String,
    pub actual_model: String,
    pub suggested_model: String,
    pub actual_cost_usd: f64,
    pub suggested_cost_usd: f64,
    pub savings_usd: f64,
    pub savings_pct: f64,
    pub turns_sampled: u64,
}

/// Aggregate deterministic retro analysis across local JSONL sessions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RetroReport {
    pub sessions_scanned: usize,
    pub sessions_kept_strong: usize,
    pub total_actual_cost_usd: f64,
    pub total_suggested_cost_usd: f64,
    pub total_savings_usd: f64,
    pub findings: Vec<RetroFinding>,
}

/// Persistent local NDJSON usage journal stored by default at `~/.kraut/usage.jsonl`.
#[derive(Debug, Clone)]
pub struct UsageLog {
    path: PathBuf,
}

impl Default for UsageLog {
    fn default() -> Self {
        Self::new()
    }
}

impl UsageLog {
    /// Creates a `UsageLog` backed by `~/.kraut/usage.jsonl`.
    pub fn new() -> Self {
        let path = dirs::home_dir()
            .map(|h| h.join(".kraut").join("usage.jsonl"))
            .unwrap_or_else(|| PathBuf::from(".kraut/usage.jsonl"));
        Self { path }
    }

    /// Creates a `UsageLog` backed by a custom file path.
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the path of the underlying JSONL file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends a single usage record as an NDJSON line, creating parent directories as needed.
    pub fn record(&self, rec: &UsageRecord) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut line = serde_json::to_string(rec)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        line.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())
    }

    /// Loads all valid usage records from the journal, skipping blank and corrupt lines.
    pub fn load_all(&self) -> Vec<UsageRecord> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str::<UsageRecord>(line).ok())
            .collect()
    }

    /// Computes all-time, today (UTC), last 7 days, per-provider, and per-model usage totals.
    pub fn summarize(&self) -> UsageSummary {
        let records = self.load_all();
        summarize_records(&records, Utc::now())
    }

    /// Formats a clean plain-text usage summary suitable for CLI, slash commands, or inspectors.
    pub fn format_table(&self) -> String {
        let summary = self.summarize();
        format_summary_table(&summary, self.path(), false)
    }

    /// Formats a usage summary with optional ANSI truecolor per-provider dots, labels, and share bar.
    pub fn format_table_colored(&self, use_color: bool) -> String {
        let summary = self.summarize();
        format_summary_table(&summary, self.path(), use_color)
    }
}

fn summarize_records(records: &[UsageRecord], now: DateTime<Utc>) -> UsageSummary {
    let today = now.date_naive();
    let last_7d_cutoff = now - Duration::days(7);

    let mut summary = UsageSummary::default();
    let mut sessions: HashSet<&str> = HashSet::new();
    let mut by_provider: BTreeMap<String, ModelUsageTotals> = BTreeMap::new();
    let mut by_model: BTreeMap<(String, String), ModelUsageTotals> = BTreeMap::new();

    for rec in records {
        let tokens = rec.total_tokens();
        summary.total_turns = summary.total_turns.saturating_add(1);
        summary.total_input_tokens = summary.total_input_tokens.saturating_add(rec.input_tokens);
        summary.total_output_tokens = summary
            .total_output_tokens
            .saturating_add(rec.output_tokens);
        summary.total_cache_read_tokens = summary
            .total_cache_read_tokens
            .saturating_add(rec.cache_read_tokens);
        summary.total_cache_write_tokens = summary
            .total_cache_write_tokens
            .saturating_add(rec.cache_write_tokens);
        summary.total_cost_usd += rec.cost_usd;

        if !rec.session_id.is_empty() {
            sessions.insert(rec.session_id.as_str());
        }

        if rec.timestamp.date_naive() == today {
            summary.today_cost_usd += rec.cost_usd;
            summary.today_tokens = summary.today_tokens.saturating_add(tokens);
        }

        if rec.timestamp >= last_7d_cutoff {
            summary.last_7d_cost_usd += rec.cost_usd;
            summary.last_7d_tokens = summary.last_7d_tokens.saturating_add(tokens);
        }

        if rec.timestamp.year() == now.year() && rec.timestamp.month() == now.month() {
            summary.this_month_cost_usd += rec.cost_usd;
            summary.this_month_tokens = summary.this_month_tokens.saturating_add(tokens);
        }

        by_provider
            .entry(rec.provider.clone())
            .or_insert_with(|| ModelUsageTotals {
                provider: rec.provider.clone(),
                model: String::new(),
                ..Default::default()
            })
            .add_record(rec);

        by_model
            .entry((rec.provider.clone(), rec.model.clone()))
            .or_insert_with(|| ModelUsageTotals {
                provider: rec.provider.clone(),
                model: rec.model.clone(),
                ..Default::default()
            })
            .add_record(rec);
    }

    summary.unique_sessions = sessions.len();

    let mut provider_rows: Vec<ModelUsageTotals> = by_provider.into_values().collect();
    sort_totals_desc(&mut provider_rows);
    summary.by_provider = provider_rows;

    let mut model_rows: Vec<ModelUsageTotals> = by_model.into_values().collect();
    sort_totals_desc(&mut model_rows);
    summary.by_model = model_rows;

    summary
}

fn sort_totals_desc(rows: &mut [ModelUsageTotals]) {
    rows.sort_by(|a, b| {
        b.cost_usd
            .total_cmp(&a.cost_usd)
            .then_with(|| b.turns.cmp(&a.turns))
            .then_with(|| a.provider.cmp(&b.provider))
            .then_with(|| a.model.cmp(&b.model))
    });
}

fn provider_ansi_rgb(provider: &str) -> (u8, u8, u8) {
    let p = provider.trim().to_ascii_lowercase();
    if p.contains("anthropic") || p == "ant" || p.contains("claude") {
        (235, 130, 82)
    } else if p.contains("openai") || p == "oai" || p.contains("codex") {
        (92, 204, 146)
    } else if p.contains("google")
        || p.contains("gemini")
        || p.contains("vertex")
        || p.contains("antigravity")
    {
        (96, 168, 252)
    } else if p.contains("openrouter") || p == "or" {
        (170, 142, 250)
    } else if p.contains("groq") {
        (245, 162, 36)
    } else if p.contains("deepseek") {
        (58, 192, 248)
    } else if p.contains("venice") {
        (244, 116, 182)
    } else if p.contains("zai") || p.contains("glm") || p.contains("zhipu") {
        (164, 228, 62)
    } else if p.contains("opencode") {
        (46, 212, 192)
    } else if p.contains("nvidia") {
        (126, 198, 28)
    } else if p.contains("github") || p.contains("copilot") {
        (176, 188, 210)
    } else if p.contains("ollama")
        || p.contains("hf")
        || p.contains("local")
        || p.contains("unsloth")
        || p.contains("hetzner")
    {
        (214, 182, 140)
    } else {
        const PALETTE: [(u8, u8, u8); 6] = [
            (90, 200, 224),
            (236, 152, 86),
            (118, 210, 140),
            (192, 138, 240),
            (110, 168, 248),
            (242, 118, 136),
        ];
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in p.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        PALETTE[(h as usize) % PALETTE.len()]
    }
}

fn ansi_fg(text: &str, rgb: (u8, u8, u8), use_color: bool) -> String {
    if use_color {
        format!("\x1b[38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
    } else {
        text.to_string()
    }
}

fn share_pct(row_cost: f64, row_turns: u64, total_cost: f64, total_turns: u64) -> f64 {
    if total_cost > 0.0 {
        (row_cost / total_cost) * 100.0
    } else if total_turns > 0 {
        (row_turns as f64 / total_turns as f64) * 100.0
    } else {
        0.0
    }
}

fn format_summary_table(summary: &UsageSummary, path: &Path, use_color: bool) -> String {
    if summary.total_turns == 0 {
        return format!("No usage recorded yet.\nLog: {}\n", path.display());
    }

    let all_time_tokens = summary
        .total_input_tokens
        .saturating_add(summary.total_output_tokens)
        .saturating_add(summary.total_cache_read_tokens)
        .saturating_add(summary.total_cache_write_tokens);

    let mut out = String::new();
    out.push_str(&format!("Kraut Code Usage ({})\n\n", path.display()));
    out.push_str("Summary\n");
    out.push_str(&format!(
        "  Today       : ${:.4}  ({} tokens)\n",
        summary.today_cost_usd,
        format_count(summary.today_tokens)
    ));
    out.push_str(&format!(
        "  Last 7 days : ${:.4}  ({} tokens)\n",
        summary.last_7d_cost_usd,
        format_count(summary.last_7d_tokens)
    ));
    out.push_str(&format!(
        "  This month  : ${:.4}  ({} tokens)\n",
        summary.this_month_cost_usd,
        format_count(summary.this_month_tokens)
    ));
    out.push_str(&format!(
        "  All time    : ${:.4}  ({} tokens, {} turns, {} sessions)\n",
        summary.total_cost_usd,
        format_count(all_time_tokens),
        format_count(summary.total_turns),
        format_count(summary.unique_sessions as u64)
    ));
    out.push_str(&format!(
        "  Breakdown   : in {} | out {} | cache read {} | cache write {}\n",
        format_count(summary.total_input_tokens),
        format_count(summary.total_output_tokens),
        format_count(summary.total_cache_read_tokens),
        format_count(summary.total_cache_write_tokens)
    ));

    if !summary.by_provider.is_empty() {
        let bar_w = 48usize;
        let mut bar = String::new();
        let mut filled = 0usize;
        for row in &summary.by_provider {
            let pct = share_pct(
                row.cost_usd,
                row.turns,
                summary.total_cost_usd,
                summary.total_turns,
            );
            let seg = ((pct / 100.0) * bar_w as f64)
                .round()
                .min((bar_w.saturating_sub(filled)) as f64) as usize;
            if seg > 0 {
                bar.push_str(&ansi_fg(
                    &"█".repeat(seg),
                    provider_ansi_rgb(&row.provider),
                    use_color,
                ));
                filled += seg;
            }
        }
        if filled < bar_w {
            bar.push_str(&"░".repeat(bar_w - filled));
        }

        let provider_w = summary
            .by_provider
            .iter()
            .map(|r| r.provider.len())
            .max()
            .unwrap_or(0)
            .max("Provider".len());
        let prefix_w = if use_color { 2 } else { 0 };
        let width = prefix_w + provider_w + 2 + 7 + 1 + 11 + 1 + 11 + 1 + 11 + 1 + 11 + 1 + 6;
        out.push_str("\nBy Provider\n");
        out.push_str(&format!("  {bar}\n"));
        out.push_str(&format!(
            "  {}{:<provider_w$}  {:>7} {:>11} {:>11} {:>11} {:>11} {:>6}\n",
            " ".repeat(prefix_w),
            "Provider",
            "Turns",
            "Input",
            "Output",
            "Cache",
            "Cost",
            "Share"
        ));
        out.push_str(&format!("  {}\n", "-".repeat(width)));
        for row in &summary.by_provider {
            let rgb = provider_ansi_rgb(&row.provider);
            let dot = if use_color {
                format!("{} ", ansi_fg("●", rgb, true))
            } else {
                String::new()
            };
            let padded_name = format!("{:<provider_w$}", row.provider);
            let pct = share_pct(
                row.cost_usd,
                row.turns,
                summary.total_cost_usd,
                summary.total_turns,
            );
            out.push_str(&format!(
                "  {dot}{}  {:>7} {:>11} {:>11} {:>11} {:>11} {:>5.1}%\n",
                ansi_fg(&padded_name, rgb, use_color),
                format_count(row.turns),
                format_count(row.input_tokens),
                format_count(row.output_tokens),
                format_count(row.cache_tokens()),
                format!("${:.4}", row.cost_usd),
                pct
            ));
        }
    }

    if !summary.by_model.is_empty() {
        let provider_w = summary
            .by_model
            .iter()
            .map(|r| r.provider.len())
            .max()
            .unwrap_or(0)
            .max("Provider".len());
        let model_w = summary
            .by_model
            .iter()
            .map(|r| r.model.len())
            .max()
            .unwrap_or(0)
            .max("Model".len());
        let prefix_w = if use_color { 2 } else { 0 };
        let width =
            prefix_w + provider_w + 2 + model_w + 2 + 7 + 1 + 11 + 1 + 11 + 1 + 11 + 1 + 11 + 1 + 6;
        out.push_str("\nBy Model\n");
        out.push_str(&format!(
            "  {}{:<provider_w$}  {:<model_w$}  {:>7} {:>11} {:>11} {:>11} {:>11} {:>6}\n",
            " ".repeat(prefix_w),
            "Provider",
            "Model",
            "Turns",
            "Input",
            "Output",
            "Cache",
            "Cost",
            "Share"
        ));
        out.push_str(&format!("  {}\n", "-".repeat(width)));
        for row in &summary.by_model {
            let rgb = provider_ansi_rgb(&row.provider);
            let dot = if use_color {
                format!("{} ", ansi_fg("●", rgb, true))
            } else {
                String::new()
            };
            let padded_provider = format!("{:<provider_w$}", row.provider);
            let pct = share_pct(
                row.cost_usd,
                row.turns,
                summary.total_cost_usd,
                summary.total_turns,
            );
            out.push_str(&format!(
                "  {dot}{}  {:<model_w$}  {:>7} {:>11} {:>11} {:>11} {:>11} {:>5.1}%\n",
                ansi_fg(&padded_provider, rgb, use_color),
                row.model,
                format_count(row.turns),
                format_count(row.input_tokens),
                format_count(row.output_tokens),
                format_count(row.cache_tokens()),
                format!("${:.4}", row.cost_usd),
                pct
            ));
        }
    }

    format!("{}\n", out.trim_end())
}

fn cheaper_model_for_complexity(
    complexity: TaskComplexity,
) -> Option<(&'static str, &'static str, u16)> {
    // Safety floor: never recommend downgrading security/audit/review tasks.
    match complexity {
        TaskComplexity::SecurityOrReview => None,
        TaskComplexity::Simple => Some(("anthropic", "claude-haiku-4-5-20251001", 40)),
        TaskComplexity::Medium => Some(("google", "gemini-2.5-flash", 60)),
        TaskComplexity::Complex => Some(("deepseek", "deepseek-chat", 72)),
    }
}

fn evaluate_retro_sample(
    session_id: &str,
    source: &str,
    prompt: &str,
    actual_model: &str,
    usage: &Usage,
    turns_sampled: u64,
) -> (Option<RetroFinding>, bool) {
    let complexity = classify_task(prompt);
    let Some((sug_provider, sug_model, _min_strength)) = cheaper_model_for_complexity(complexity)
    else {
        return (None, true);
    };

    let actual_cost = lookup_pricing_cached("anthropic", actual_model).calculate_cost(usage);
    let sug_cost = lookup_pricing_cached(sug_provider, sug_model).calculate_cost(usage);

    // Only suggest when savings are meaningful and the model actually differs.
    if actual_model.contains(sug_model) || actual_cost <= 0.0005 || sug_cost >= actual_cost * 0.85 {
        return (None, false);
    }
    let _ = rank_model(actual_model);
    let savings = (actual_cost - sug_cost).max(0.0);
    let savings_pct = (savings / actual_cost) * 100.0;
    let preview: String = prompt.replace('\n', " ").chars().take(64).collect();
    (
        Some(RetroFinding {
            session_id: session_id.chars().take(12).collect(),
            source: source.to_string(),
            prompt_preview: preview,
            complexity: complexity.to_string(),
            actual_model: actual_model.to_string(),
            suggested_model: format!("{sug_provider}:{sug_model}"),
            actual_cost_usd: actual_cost,
            suggested_cost_usd: sug_cost,
            savings_usd: savings,
            savings_pct,
            turns_sampled,
        }),
        false,
    )
}

/// Deterministically analyzes local Claude/Kraut JSONL sessions to estimate how much cheaper
/// each task could have run using the cheapest model suited for its complexity tier.
/// Skips huge base64 lines and enforces the security/review safety floor.
pub fn analyze_retro_sessions(max_sessions: usize) -> RetroReport {
    let mut report = RetroReport::default();
    let sessions: Vec<_> = scan_all_sessions()
        .into_iter()
        .filter(|s| s.source == SessionSource::ClaudeCode)
        .take(max_sessions.max(1))
        .collect();

    for s in sessions {
        let jsonl_path = if s.path.is_file() {
            s.path.clone()
        } else {
            continue;
        };
        let Ok(file) = std::fs::File::open(&jsonl_path) else {
            continue;
        };
        let reader = BufReader::new(file);
        let mut first_prompt = String::new();
        let mut model_seen = String::new();
        let mut usage = Usage::default();
        let mut turns = 0_u64;

        for line in reader.lines().take(600).flatten() {
            if line.len() > 200_000 || line.contains("\"base64\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            let role = v
                .get("role")
                .or_else(|| v.get("message").and_then(|m| m.get("role")))
                .and_then(|r| r.as_str())
                .or_else(|| v.get("type").and_then(|t| t.as_str()));

            if first_prompt.is_empty() && role == Some("user") {
                if let Some(txt) = v
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(|c| c.as_str())
                    .or_else(|| v.get("content").and_then(|c| c.as_str()))
                {
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() {
                        first_prompt = trimmed.to_string();
                    }
                }
            }

            let msg_obj = v.get("message").unwrap_or(&v);
            if model_seen.is_empty()
                && let Some(m) = msg_obj
                    .get("model")
                    .or_else(|| v.get("model"))
                    .and_then(|x| x.as_str())
                && !m.trim().is_empty()
            {
                model_seen = m.trim().to_string();
            }
            if let Some(u) = msg_obj.get("usage") {
                usage.input_tokens = usage
                    .input_tokens
                    .saturating_add(u.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0));
                usage.output_tokens = usage
                    .output_tokens
                    .saturating_add(u.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0));
                usage.cache_read_input_tokens = usage.cache_read_input_tokens.saturating_add(
                    u.get("cache_read_input_tokens")
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0),
                );
                usage.cache_creation_input_tokens =
                    usage.cache_creation_input_tokens.saturating_add(
                        u.get("cache_creation_input_tokens")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0),
                    );
                turns = turns.saturating_add(1);
            }
        }

        if first_prompt.is_empty() || model_seen.is_empty() || turns == 0 {
            continue;
        }
        report.sessions_scanned += 1;
        let (finding, kept_strong) = evaluate_retro_sample(
            &s.id,
            s.source.slug(),
            &first_prompt,
            &model_seen,
            &usage,
            turns,
        );
        if kept_strong {
            report.sessions_kept_strong += 1;
        }
        if let Some(f) = finding {
            report.total_actual_cost_usd += f.actual_cost_usd;
            report.total_suggested_cost_usd += f.suggested_cost_usd;
            report.total_savings_usd += f.savings_usd;
            report.findings.push(f);
        }
    }

    report
        .findings
        .sort_by(|a, b| b.savings_usd.total_cmp(&a.savings_usd));
    report
}

/// Formats a `RetroReport` as a concise plain-text cost-savings report.
pub fn format_retro_report(report: &RetroReport) -> String {
    if report.sessions_scanned == 0 {
        return "Retro Cost Analysis: no Claude/Kraut JSONL sessions with usage found.\n"
            .to_string();
    }
    let mut out = String::new();
    let pct = if report.total_actual_cost_usd > 0.0 {
        (report.total_savings_usd / report.total_actual_cost_usd) * 100.0
    } else {
        0.0
    };
    out.push_str(&format!(
        "Retro Cost Analysis (sampled {} local JSONL session(s))\n",
        report.sessions_scanned
    ));
    out.push_str(&format!(
        "  Est. actual (over-provisioned): ${:.4}\n  Cheapest matching tier        : ${:.4}\n  Potential savings             : ${:.4} ({:.1}%)\n",
        report.total_actual_cost_usd,
        report.total_suggested_cost_usd,
        report.total_savings_usd,
        pct
    ));
    if report.sessions_kept_strong > 0 {
        out.push_str(&format!(
            "  Safety floor kept strong      : {} security/review session(s)\n",
            report.sessions_kept_strong
        ));
    }
    if report.findings.is_empty() {
        out.push_str("\n  ✓ No obvious over-provisioned sessions found.\n");
        return out;
    }
    out.push_str("\nTop savings opportunities:\n");
    for f in report.findings.iter().take(12) {
        out.push_str(&format!(
            "  • {} [{}] {} -> {} (save ${:.4} / {:.0}%)\n    \"{}\"\n",
            f.session_id,
            f.complexity,
            f.actual_model,
            f.suggested_model,
            f.savings_usd,
            f.savings_pct,
            f.prompt_preview
        ));
    }
    out
}

fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use uuid::Uuid;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("kraut-usage-test-{label}-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_record(
        timestamp: DateTime<Utc>,
        session_id: &str,
        provider: &str,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
        cache_read_tokens: u64,
        cache_write_tokens: u64,
        cost_usd: f64,
    ) -> UsageRecord {
        UsageRecord {
            timestamp,
            session_id: session_id.to_string(),
            provider: provider.to_string(),
            model: model.to_string(),
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            cost_usd,
        }
    }

    fn assert_close(actual: f64, expected: f64) {
        let diff = (actual - expected).abs();
        assert!(
            diff < 1e-9,
            "expected {expected}, got {actual} (diff {diff})"
        );
    }

    #[test]
    fn default_path_ends_with_kraut_usage_jsonl() {
        let log = UsageLog::new();
        assert!(log.path().ends_with(".kraut/usage.jsonl"));
    }

    #[test]
    fn record_creates_parent_dirs_and_appends_ndjson() {
        let tmp = TempDirGuard::new("append");
        let path = tmp.path().join("nested").join("dir").join("usage.jsonl");
        let log = UsageLog::with_path(path.clone());

        let t1 = Utc.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
        let t2 = Utc.with_ymd_and_hms(2026, 12, 30, 11, 0, 0).unwrap();
        let r1 = make_record(
            t1,
            "s1",
            "anthropic",
            "claude-sonnet-4",
            100,
            50,
            20,
            10,
            0.01,
        );
        let r2 = make_record(t2, "s2", "openai", "gpt-5", 200, 80, 0, 0, 0.02);

        log.record(&r1).expect("record first");
        log.record(&r2).expect("record second");

        let raw = std::fs::read_to_string(&path).expect("read journal");
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines.len(), 2);

        let loaded = log.load_all();
        assert_eq!(loaded, vec![r1, r2]);
    }

    #[test]
    fn load_all_skips_missing_file_blank_and_corrupt_lines() {
        let tmp = TempDirGuard::new("corrupt");
        let path = tmp.path().join("usage.jsonl");
        let log = UsageLog::with_path(path.clone());

        // Missing file returns empty.
        assert!(log.load_all().is_empty());

        let t1 = Utc.with_ymd_and_hms(2026, 12, 29, 9, 0, 0).unwrap();
        let r1 = make_record(t1, "s1", "anthropic", "claude-haiku", 50, 25, 5, 0, 0.001);
        let valid_json = serde_json::to_string(&r1).expect("serialize valid");

        // Minimal line without optional default fields should also deserialize.
        let minimal_json = r#"{"timestamp":"2026-12-30T08:00:00Z","session_id":"s2","provider":"gemini","model":"gemini-2.5-pro","input_tokens":10,"output_tokens":20}"#;

        let content = format!(
            "\nnot json at all\n{valid_json}\n   \n{{\"bad\":true}}\n{minimal_json}\n{{truncated\n"
        );
        std::fs::write(&path, content).expect("write mixed file");

        let loaded = log.load_all();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0], r1);
        assert_eq!(loaded[1].session_id, "s2");
        assert_eq!(loaded[1].provider, "gemini");
        assert_eq!(loaded[1].cache_read_tokens, 0);
        assert_eq!(loaded[1].cache_write_tokens, 0);
        assert_close(loaded[1].cost_usd, 0.0);
    }

    #[test]
    fn summarize_aggregates_today_last_7d_and_all_time() {
        let now = Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();

        let records = vec![
            // Today (same UTC date, earlier hour)
            make_record(
                Utc.with_ymd_and_hms(2026, 12, 30, 0, 1, 0).unwrap(),
                "s-today",
                "anthropic",
                "claude-sonnet-4",
                100,
                50,
                25,
                5,
                0.10,
            ),
            // 3 days ago (in last 7d, not today)
            make_record(
                Utc.with_ymd_and_hms(2026, 12, 27, 15, 0, 0).unwrap(),
                "s-today",
                "openai",
                "gpt-5",
                200,
                100,
                0,
                0,
                0.30,
            ),
            // Exactly 7 days ago (inclusive boundary)
            make_record(
                now - Duration::days(7),
                "s-7d",
                "anthropic",
                "claude-opus-4",
                300,
                100,
                50,
                0,
                0.50,
            ),
            // 7 days + 1 second ago (outside last 7d, still in all-time)
            make_record(
                now - Duration::days(7) - Duration::seconds(1),
                "s-old",
                "gemini",
                "gemini-2.5-flash",
                400,
                200,
                100,
                100,
                0.05,
            ),
        ];

        let summary = summarize_records(&records, now);

        assert_eq!(summary.total_turns, 4);
        assert_eq!(summary.unique_sessions, 3);
        assert_eq!(summary.total_input_tokens, 1_000);
        assert_eq!(summary.total_output_tokens, 450);
        assert_eq!(summary.total_cache_read_tokens, 175);
        assert_eq!(summary.total_cache_write_tokens, 105);
        assert_close(summary.total_cost_usd, 0.95);

        assert_eq!(summary.today_tokens, 180);
        assert_close(summary.today_cost_usd, 0.10);

        // today (180) + 3d ago (300) + exact 7d ago (450) = 930
        assert_eq!(summary.last_7d_tokens, 930);
        assert_close(summary.last_7d_cost_usd, 0.90);
    }

    #[test]
    fn summarize_sorts_by_provider_and_model_descending_by_cost() {
        let now = Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();

        let records = vec![
            make_record(now, "s1", "gemini", "flash", 10, 10, 0, 0, 0.05),
            make_record(now, "s1", "anthropic", "haiku", 20, 20, 5, 5, 0.02),
            make_record(now, "s2", "openai", "gpt-5", 30, 30, 0, 0, 0.40),
            make_record(now, "s2", "anthropic", "opus", 40, 40, 10, 0, 0.50),
            make_record(now, "s3", "anthropic", "opus", 60, 60, 20, 10, 0.25),
            // Same model name under a different provider must stay separate.
            make_record(now, "s3", "openrouter", "opus", 15, 15, 0, 0, 0.10),
        ];

        let summary = summarize_records(&records, now);

        let provider_order: Vec<(&str, u64, f64)> = summary
            .by_provider
            .iter()
            .map(|r| (r.provider.as_str(), r.turns, r.cost_usd))
            .collect();
        assert_eq!(provider_order.len(), 4);
        assert_eq!(provider_order[0].0, "anthropic");
        assert_eq!(provider_order[0].1, 3);
        assert_close(provider_order[0].2, 0.77);
        assert_eq!(provider_order[1].0, "openai");
        assert_close(provider_order[1].2, 0.40);
        assert_eq!(provider_order[2].0, "openrouter");
        assert_close(provider_order[2].2, 0.10);
        assert_eq!(provider_order[3].0, "gemini");
        assert_close(provider_order[3].2, 0.05);

        let model_order: Vec<(&str, &str, u64, f64)> = summary
            .by_model
            .iter()
            .map(|r| (r.provider.as_str(), r.model.as_str(), r.turns, r.cost_usd))
            .collect();
        assert_eq!(model_order.len(), 5);
        assert_eq!(
            (model_order[0].0, model_order[0].1, model_order[0].2),
            ("anthropic", "opus", 2)
        );
        assert_close(model_order[0].3, 0.75);
        assert_eq!((model_order[1].0, model_order[1].1), ("openai", "gpt-5"));
        assert_close(model_order[1].3, 0.40);
        assert_eq!((model_order[2].0, model_order[2].1), ("openrouter", "opus"));
        assert_close(model_order[2].3, 0.10);
        assert_eq!((model_order[3].0, model_order[3].1), ("gemini", "flash"));
        assert_close(model_order[3].3, 0.05);
        assert_eq!((model_order[4].0, model_order[4].1), ("anthropic", "haiku"));
        assert_close(model_order[4].3, 0.02);
    }

    #[test]
    fn summarize_empty_and_format_table() {
        let tmp = TempDirGuard::new("format");
        let path = tmp.path().join("usage.jsonl");
        let log = UsageLog::with_path(path.clone());

        let empty_text = log.format_table();
        assert!(empty_text.contains("No usage recorded yet."));
        assert!(empty_text.contains(&path.display().to_string()));
        assert!(empty_text.ends_with('\n'));

        let now = Utc::now();
        log.record(&make_record(
            now,
            "sess-1",
            "anthropic",
            "claude-sonnet-4-20250514",
            1_200,
            400,
            150,
            50,
            0.0123,
        ))
        .expect("record sample");

        let table = log.format_table();
        assert!(table.contains("Kraut Code Usage"));
        assert!(table.contains("Today"));
        assert!(table.contains("Last 7 days"));
        assert!(table.contains("All time"));
        assert!(table.contains("By Provider"));
        assert!(table.contains("By Model"));
        assert!(table.contains("anthropic"));
        assert!(table.contains("claude-sonnet-4-20250514"));
        assert!(table.contains("1,200"));
        assert!(table.contains("$0.0123"));
    }

    #[test]
    fn format_count_adds_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_000), "1,000");
        assert_eq!(format_count(12_345_678), "12,345,678");
    }

    #[test]
    fn record_and_summarize_roundtrip_via_usage_log_api() {
        let tmp = TempDirGuard::new("roundtrip");
        let path = tmp.path().join("usage.jsonl");
        let log = UsageLog::with_path(path);

        let now = Utc::now();
        log.record(&make_record(
            now, "a", "openai", "gpt-5", 100, 50, 0, 0, 0.25,
        ))
        .unwrap();
        log.record(&make_record(
            now - Duration::days(10),
            "b",
            "anthropic",
            "claude-sonnet-4",
            200,
            100,
            50,
            25,
            0.75,
        ))
        .unwrap();

        let summary = log.summarize();
        assert_eq!(summary.total_turns, 2);
        assert_eq!(summary.unique_sessions, 2);
        assert_close(summary.total_cost_usd, 1.0);
        assert_close(summary.today_cost_usd, 0.25);
        assert_eq!(summary.today_tokens, 150);
        assert_close(summary.last_7d_cost_usd, 0.25);
        assert_eq!(summary.last_7d_tokens, 150);
        assert_eq!(summary.by_provider[0].provider, "anthropic");
        assert_eq!(summary.by_provider[1].provider, "openai");
        let text = log.format_table();
        assert!(text.contains("This month"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn summarize_this_month_filters_calendar_month_deterministically() {
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let dec_start = Utc.with_ymd_and_hms(2026, 12, 1, 0, 5, 0).unwrap();
        let nov_end = Utc.with_ymd_and_hms(2026, 11, 30, 23, 55, 0).unwrap();
        let records = vec![
            make_record(now, "s1", "anthropic", "haiku", 100, 20, 0, 0, 0.10),
            make_record(dec_start, "s2", "anthropic", "sonnet", 200, 30, 0, 0, 0.40),
            make_record(nov_end, "s3", "anthropic", "opus", 1000, 500, 0, 0, 9.99),
        ];
        let summary = summarize_records(&records, now);
        assert_close(summary.this_month_cost_usd, 0.50);
        assert_eq!(summary.this_month_tokens, 350);
        assert_close(summary.total_cost_usd, 10.49);
    }

    #[test]
    fn retro_analysis_respects_safety_floor_and_finds_cheaper_tier() {
        let u = Usage {
            input_tokens: 50_000,
            output_tokens: 5_000,
            ..Default::default()
        };
        let (sec_finding, kept_strong) = evaluate_retro_sample(
            "sess-sec",
            "claude",
            "Perform a security audit of auth token verification",
            "claude-opus-4-6",
            &u,
            2,
        );
        assert!(kept_strong);
        assert!(sec_finding.is_none());

        let (simple_finding, kept_simple) = evaluate_retro_sample(
            "sess-simple",
            "claude",
            "say hello",
            "claude-opus-4-6",
            &u,
            1,
        );
        assert!(!kept_simple);
        let f = simple_finding.expect("expected cheaper model recommendation");
        assert!(f.savings_usd > 0.0);
        assert!(f.suggested_model.contains("haiku"));
    }

    #[test]
    fn colored_usage_table_adds_ansi_bars_and_share_column() {
        let now = Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap();
        let records = vec![
            make_record(
                now,
                "s1",
                "anthropic",
                "claude-sonnet-4-6",
                100,
                50,
                0,
                0,
                0.75,
            ),
            make_record(now, "s2", "openai", "gpt-5.4", 80, 40, 0, 0, 0.25),
        ];
        let summary = summarize_records(&records, now);
        let path = Path::new("/tmp/usage.jsonl");

        let plain = format_summary_table(&summary, path, false);
        assert!(!plain.contains("\x1b["));
        assert!(plain.contains("Share"));
        assert!(plain.contains("75.0%"));
        assert!(plain.contains("25.0%"));
        assert!(plain.contains("By Model"));

        let colored = format_summary_table(&summary, path, true);
        assert!(colored.contains("\x1b[38;2;235;130;82m")); // anthropic terracotta
        assert!(colored.contains("\x1b[38;2;92;204;146m")); // openai emerald
        assert!(colored.contains('█'));
        assert!(colored.contains('●'));
    }
}
