//! Local USDC micro-unit spend-cap ledger for x402 agentic payments.
//!
//! Mirrors the pure-Rust design of Azul's `azlin-credits`:
//! - Amounts are integer `u64` millionths of a USD/USDC (`1_000_000` = `$1.00`, matching USDC's
//!   6 decimals 1:1).
//! - Requests place a **hold** before signing, bounded by both a per-query cap (default `$0.05`)
//!   and a calendar-month UTC cap (default `$5.00`).
//! - On HTTP 200 the hold is **settled** into a receipt; on failure/timeout it is **released**.
//! - Duplicate `source_id` values are idempotent (never charged twice).

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Default monthly x402 cap: `$5.00` USDC (`5_000_000` micros).
pub const DEFAULT_MONTHLY_CAP_MICROS: u64 = 5_000_000;
/// Default per-query x402 cap: `$0.05` USDC (`50_000` micros).
pub const DEFAULT_PER_QUERY_CAP_MICROS: u64 = 50_000;
/// Default Brave Search x402 query price: `$0.005` USDC (`5_000` micros).
pub const BRAVE_X402_QUERY_MICROS: u64 = 5_000;
const MAX_SEEN_IDS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct X402Hold {
    pub id: String,
    pub month: String,
    pub amount_micros: u64,
    pub endpoint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct X402Receipt {
    pub id: String,
    pub month: String,
    pub amount_micros: u64,
    pub endpoint: String,
    pub receipt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct X402BudgetLedger {
    pub monthly_cap_micros: u64,
    pub per_query_cap_micros: u64,
    #[serde(default)]
    pub holds: BTreeMap<String, X402Hold>,
    #[serde(default)]
    pub settled: Vec<X402Receipt>,
    #[serde(default)]
    pub seen_ids: Vec<String>,
}

impl Default for X402BudgetLedger {
    fn default() -> Self {
        Self {
            monthly_cap_micros: DEFAULT_MONTHLY_CAP_MICROS,
            per_query_cap_micros: DEFAULT_PER_QUERY_CAP_MICROS,
            holds: BTreeMap::new(),
            settled: Vec::new(),
            seen_ids: Vec::new(),
        }
    }
}

pub fn current_utc_month() -> String {
    Utc::now().format("%Y-%m").to_string()
}

pub fn x402_budget_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("x402-budget.json")
}

/// Format integer micros (6 decimal places) cleanly as USD/USDC.
pub fn format_micros(micros: u64) -> String {
    let whole = micros / 1_000_000;
    let frac = micros % 1_000_000;
    if frac == 0 {
        format!("{whole}.00")
    } else if frac.is_multiple_of(10_000) {
        format!("{whole}.{:02}", frac / 10_000)
    } else {
        let mut s = format!("{whole}.{frac:06}");
        while s.ends_with('0') {
            s.pop();
        }
        s
    }
}

/// Parse a USD string (e.g. `"5"`, `"0.05"`, `"2.50"`) into integer micros without float drift.
pub fn parse_usd_to_micros(raw: &str) -> Option<u64> {
    let s = raw.trim().trim_start_matches('$');
    if s.is_empty() {
        return None;
    }
    let (whole_s, frac_s) = s.split_once('.').unwrap_or((s, ""));
    if !whole_s.bytes().all(|b| b.is_ascii_digit())
        || !frac_s.bytes().all(|b| b.is_ascii_digit())
        || frac_s.len() > 6
    {
        return None;
    }
    let whole: u64 = if whole_s.is_empty() {
        0
    } else {
        whole_s.parse().ok()?
    };
    let mut frac: u64 = if frac_s.is_empty() {
        0
    } else {
        frac_s.parse().ok()?
    };
    for _ in frac_s.len()..6 {
        frac = frac.checked_mul(10)?;
    }
    whole.checked_mul(1_000_000)?.checked_add(frac)
}

/// Extract the requested USDC base-unit amount from an x402 HTTP 402 challenge payload.
pub fn parse_challenge_amount_micros(challenge: &str) -> u64 {
    if let Ok(val) = serde_json::from_str::<Value>(challenge) {
        let candidates = [
            val.pointer("/accepts/0/maxAmountRequired"),
            val.pointer("/accepts/0/amount"),
            val.get("maxAmountRequired"),
            val.get("amount"),
        ];
        for c in candidates.into_iter().flatten() {
            if let Some(n) = c.as_u64() {
                return n;
            }
            if let Some(s) = c.as_str()
                && let Ok(n) = s.trim().parse::<u64>()
            {
                return n;
            }
        }
    }
    BRAVE_X402_QUERY_MICROS
}

impl X402BudgetLedger {
    pub fn load_from(path: &Path) -> Self {
        let mut ledger: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if let Ok(v) = std::env::var("KRAUT_X402_MONTHLY_CAP_USD")
            && let Some(m) = parse_usd_to_micros(&v)
        {
            ledger.monthly_cap_micros = m;
        }
        if let Ok(v) = std::env::var("KRAUT_X402_MAX_QUERY_USD")
            && let Some(m) = parse_usd_to_micros(&v)
        {
            ledger.per_query_cap_micros = m;
        }
        ledger
    }

    pub fn load_default() -> Self {
        Self::load_from(&x402_budget_path())
    }

    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        std::fs::write(path, body)?;
        Ok(())
    }

    pub fn save_default(&self) -> anyhow::Result<()> {
        self.save_to(&x402_budget_path())
    }

    pub fn spent_in_month(&self, month: &str) -> u64 {
        self.settled
            .iter()
            .filter(|r| r.month == month)
            .map(|r| r.amount_micros)
            .fold(0u64, u64::saturating_add)
    }

    pub fn held_in_month(&self, month: &str) -> u64 {
        self.holds
            .values()
            .filter(|h| h.month == month)
            .map(|h| h.amount_micros)
            .fold(0u64, u64::saturating_add)
    }

    /// Reserve `amount_micros` for `source_id`.
    /// Returns `Ok(true)` if a new hold was created, `Ok(false)` if `source_id` was already seen,
    /// or `Err(refusal_message)` if the per-query or monthly cap would be exceeded.
    pub fn reserve(
        &mut self,
        source_id: &str,
        endpoint: &str,
        amount_micros: u64,
        month: &str,
    ) -> Result<bool, String> {
        if self.seen_ids.iter().any(|id| id == source_id) {
            return Ok(false);
        }
        if amount_micros > self.per_query_cap_micros {
            return Err(format!(
                "x402 query cap exceeded: request asks for ${} USDC, max per query is ${} USDC. Raise via `kraut auth x402-budget --max-query-usd <AMOUNT>`.",
                format_micros(amount_micros),
                format_micros(self.per_query_cap_micros),
            ));
        }
        let used = self
            .spent_in_month(month)
            .saturating_add(self.held_in_month(month));
        if used.saturating_add(amount_micros) > self.monthly_cap_micros {
            return Err(format!(
                "x402 spend limit reached: ${} of ${} USDC used/held in {month} (request needs ${}). Raise via `kraut auth x402-budget --monthly-usd <AMOUNT>`.",
                format_micros(used),
                format_micros(self.monthly_cap_micros),
                format_micros(amount_micros),
            ));
        }
        self.seen_ids.push(source_id.to_string());
        if self.seen_ids.len() > MAX_SEEN_IDS {
            let drain = self.seen_ids.len() - MAX_SEEN_IDS;
            self.seen_ids.drain(..drain);
        }
        self.holds.insert(
            source_id.to_string(),
            X402Hold {
                id: source_id.to_string(),
                month: month.to_string(),
                amount_micros,
                endpoint: endpoint.to_string(),
            },
        );
        Ok(true)
    }

    pub fn settle(&mut self, source_id: &str, actual_micros: u64, receipt: Option<String>) {
        if let Some(hold) = self.holds.remove(source_id) {
            self.settled.push(X402Receipt {
                id: hold.id,
                month: hold.month,
                amount_micros: actual_micros,
                endpoint: hold.endpoint,
                receipt,
            });
        }
    }

    pub fn release(&mut self, source_id: &str) {
        self.holds.remove(source_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_parses_usdc_micros_without_drift() {
        assert_eq!(format_micros(5_000), "0.005");
        assert_eq!(format_micros(50_000), "0.05");
        assert_eq!(format_micros(5_000_000), "5.00");
        assert_eq!(parse_usd_to_micros("$5"), Some(5_000_000));
        assert_eq!(parse_usd_to_micros("0.005"), Some(5_000));
        assert_eq!(parse_usd_to_micros("1.234567"), Some(1_234_567));
        assert!(parse_usd_to_micros("1.2345678").is_none());
        assert!(parse_usd_to_micros("-1").is_none());
    }

    #[test]
    fn ledger_enforces_caps_idempotency_and_releases_on_failure() {
        let mut ledger = X402BudgetLedger {
            monthly_cap_micros: 12_000,
            per_query_cap_micros: 10_000,
            ..Default::default()
        };
        assert_eq!(
            ledger.reserve("q1", "https://brave", 5_000, "2026-12"),
            Ok(true)
        );
        // Duplicate ID is idempotent.
        assert_eq!(
            ledger.reserve("q1", "https://brave", 5_000, "2026-12"),
            Ok(false)
        );
        ledger.settle("q1", 5_000, Some("tx1".into()));
        assert_eq!(ledger.spent_in_month("2026-12"), 5_000);
        assert_eq!(ledger.held_in_month("2026-12"), 0);

        // Exceeds per-query cap.
        let err_q = ledger
            .reserve("q2", "https://brave", 11_000, "2026-12")
            .unwrap_err();
        assert!(err_q.contains("query cap exceeded"));

        // Hold & release restores available budget.
        assert_eq!(
            ledger.reserve("q3", "https://brave", 6_000, "2026-12"),
            Ok(true)
        );
        let err_m = ledger
            .reserve("q4", "https://brave", 5_000, "2026-12")
            .unwrap_err();
        assert!(err_m.contains("spend limit reached"));

        ledger.release("q3");
        assert_eq!(
            ledger.reserve("q4", "https://brave", 5_000, "2026-12"),
            Ok(true)
        );
    }

    #[test]
    fn extracts_amount_from_x402_challenge_json() {
        let c = r#"{"accepts":[{"scheme":"exact","network":"eip155:8453","maxAmountRequired":"7500"}]}"#;
        assert_eq!(parse_challenge_amount_micros(c), 7_500);
        assert_eq!(
            parse_challenge_amount_micros("not-json"),
            BRAVE_X402_QUERY_MICROS
        );
    }
}
