use crate::pricing::{ModelPricing, lookup_pricing};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const MODELS_DEV_URL: &str = "https://models.dev/api.json";
const DEFAULT_TTL_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedModelRate {
    pub input_per_m: f64,
    pub output_per_m: f64,
    #[serde(default)]
    pub cache_read_per_m: f64,
    #[serde(default)]
    pub cache_write_per_m: f64,
    #[serde(default)]
    pub context_window: u64,
    #[serde(default)]
    pub max_output: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PricingCacheFile {
    pub fetched_at: Option<DateTime<Utc>>,
    pub source: Option<String>,
    #[serde(default)]
    pub models: BTreeMap<String, CachedModelRate>,
}

pub fn pricing_cache_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kraut")
        .join("pricing-cache.json")
}

pub fn load_pricing_cache() -> Option<PricingCacheFile> {
    load_pricing_cache_from(&pricing_cache_path())
}

pub fn load_pricing_cache_from(path: &Path) -> Option<PricingCacheFile> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn is_cache_fresh(cache: &PricingCacheFile) -> bool {
    cache
        .fetched_at
        .is_some_and(|ts| (Utc::now() - ts).num_seconds() < DEFAULT_TTL_SECS)
}

/// Look up pricing checking the local `~/.kraut/pricing-cache.json` read-through
/// cache first, falling back to the built-in catalog in `crate::pricing`.
pub fn lookup_pricing_cached(provider_id: &str, model_id: &str) -> ModelPricing {
    if let Some(cache) = load_pricing_cache()
        && let Some(hit) = lookup_in_cache(&cache, provider_id, model_id)
    {
        return hit;
    }
    lookup_pricing(provider_id, model_id)
}

pub fn lookup_in_cache(
    cache: &PricingCacheFile,
    provider_id: &str,
    model_id: &str,
) -> Option<ModelPricing> {
    let p = provider_id.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();
    let candidates = [format!("{p}/{m}"), format!("{p}:{m}"), m.clone()];
    for key in candidates {
        if let Some(r) = cache.models.get(&key) {
            return Some(ModelPricing {
                input_per_m: r.input_per_m,
                output_per_m: r.output_per_m,
                cache_read_per_m: r.cache_read_per_m,
                cache_write_per_m: r.cache_write_per_m,
                context_window: if r.context_window > 0 {
                    r.context_window
                } else {
                    128_000
                },
                max_output: if r.max_output > 0 {
                    r.max_output
                } else {
                    8_192
                },
                estimated: false,
            });
        }
    }
    None
}

/// Parse `https://models.dev/api.json` payload into our compact disk cache format.
pub fn parse_models_dev_json(val: &Value) -> PricingCacheFile {
    let mut models = BTreeMap::new();
    if let Some(providers) = val.as_object() {
        for (provider_id, p_val) in providers {
            let Some(m_map) = p_val.get("models").and_then(Value::as_object) else {
                continue;
            };
            let p_lower = provider_id.to_ascii_lowercase();
            for (model_id, m_val) in m_map {
                let Some(cost) = m_val.get("cost").and_then(Value::as_object) else {
                    continue;
                };
                let input = cost.get("input").and_then(Value::as_f64).unwrap_or(0.0);
                let output = cost.get("output").and_then(Value::as_f64).unwrap_or(0.0);
                let cache_read = cost
                    .get("cache_read")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let cache_write = cost
                    .get("cache_write")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let limit = m_val.get("limit").and_then(Value::as_object);
                let ctx = limit
                    .and_then(|l| l.get("context"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let max_out = limit
                    .and_then(|l| l.get("output"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let key = format!("{p_lower}/{}", model_id.to_ascii_lowercase());
                models.insert(
                    key,
                    CachedModelRate {
                        input_per_m: input,
                        output_per_m: output,
                        cache_read_per_m: cache_read,
                        cache_write_per_m: cache_write,
                        context_window: ctx,
                        max_output: max_out,
                    },
                );
            }
        }
    }
    PricingCacheFile {
        fetched_at: Some(Utc::now()),
        source: Some(MODELS_DEV_URL.to_string()),
        models,
    }
}

/// Fetch live pricing from `https://models.dev/api.json` and save atomically
/// to `~/.kraut/pricing-cache.json`.
pub async fn refresh_pricing_cache() -> anyhow::Result<PricingCacheFile> {
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()?;
    let val: Value = client
        .get(MODELS_DEV_URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let cache = parse_models_dev_json(&val);
    let path = pricing_cache_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&cache)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_models_dev_payload_and_looks_up_rates() {
        let payload = serde_json::json!({
            "anthropic": {
                "models": {
                    "claude-sonnet-4-6": {
                        "cost": { "input": 3.0, "output": 15.0, "cache_read": 0.3, "cache_write": 3.75 },
                        "limit": { "context": 200000, "output": 16384 }
                    }
                }
            }
        });
        let cache = parse_models_dev_json(&payload);
        assert_eq!(cache.models.len(), 1);
        assert!(is_cache_fresh(&cache));
        let hit = lookup_in_cache(&cache, "anthropic", "claude-sonnet-4-6").unwrap();
        assert_eq!(hit.input_per_m, 3.0);
        assert_eq!(hit.output_per_m, 15.0);
        assert_eq!(hit.cache_read_per_m, 0.3);
        assert_eq!(hit.context_window, 200_000);
        assert!(!hit.estimated);
    }
}
