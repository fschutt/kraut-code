use super::anthropic::AnthropicProvider;
use super::bedrock::{BedrockAuth, BedrockProvider, resolve_bedrock_region};
use super::gemini::GeminiProvider;
use super::openai_compat::OpenAiCompatProvider;
use super::{AnyProvider, ProviderError};
use kraut_config::{
    BUILTIN_PROVIDERS, ProviderConfig, ProviderDescriptor, ProviderKind, ProvidersFile, Settings,
    builtin_provider, canonical_provider_id, parse_model_spec_with_custom,
    resolve_anthropic_auth_token, resolve_provider_key,
};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ProviderInfo {
    pub id: String,
    pub display_name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub env_vars: Vec<String>,
    pub needs_api_key: bool,
    pub configured: bool,
    pub is_custom: bool,
    pub default_model: Option<String>,
    pub models: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderRegistry {
    providers_file: ProvidersFile,
    settings: Settings,
}

impl ProviderRegistry {
    pub fn new(cwd: &Path, settings: Settings) -> Self {
        let providers_file = ProvidersFile::load(cwd);
        Self {
            providers_file,
            settings,
        }
    }

    pub fn from_parts(providers_file: ProvidersFile, settings: Settings) -> Self {
        Self {
            providers_file,
            settings,
        }
    }

    pub fn providers_file(&self) -> &ProvidersFile {
        &self.providers_file
    }

    pub fn set_base_url_override(&mut self, provider_id: &str, base_url: String) {
        let canonical = kraut_config::canonical_provider_id(provider_id);
        let mut cfg = self
            .providers_file
            .get(&canonical)
            .cloned()
            .unwrap_or_default();
        cfg.base_url = Some(base_url);
        self.providers_file.upsert(canonical, cfg);
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn default_provider(&self) -> Option<&str> {
        self.settings
            .default_provider
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.providers_file
                    .default_provider
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }

    /// Resolve a raw model spec (e.g. `openai/gpt-5`, `openrouter/anthropic/claude-sonnet-4`,
    /// `ollama/qwen3-coder`, `sonnet`) into `(provider_id, model_id)`.
    pub fn resolve_spec(&self, raw_model: &str) -> (String, String) {
        let custom_ids = self.providers_file.custom_ids();
        parse_model_spec_with_custom(raw_model, self.default_provider(), &custom_ids)
    }

    /// Return the configured default model for a provider, if any.
    pub fn default_model_for(&self, provider_id: &str) -> Option<String> {
        let canonical = canonical_provider_id(provider_id);
        if let Some(cfg) = self.providers_file.get(&canonical) {
            if let Some(m) = cfg
                .default_model
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                return Some(m.to_string());
            }
            if let Some(m) = cfg.models.first() {
                return Some(m.clone());
            }
        }
        builtin_provider(&canonical).and_then(|d| d.sample_models.first().map(|s| (*s).to_string()))
    }

    /// List all built-in and custom providers along with configuration status.
    pub fn list_providers(&self) -> Vec<ProviderInfo> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();

        for desc in BUILTIN_PROVIDERS {
            seen.insert(desc.id.to_string());
            let custom_cfg = self.providers_file.get(desc.id);
            out.push(self.describe_provider(Some(desc), desc.id, custom_cfg));
        }

        for (id, cfg) in &self.providers_file.providers {
            let canonical = canonical_provider_id(id);
            if seen.insert(canonical.clone()) {
                out.push(self.describe_provider(None, &canonical, Some(cfg)));
            }
        }

        out
    }

    fn describe_provider(
        &self,
        desc: Option<&ProviderDescriptor>,
        id: &str,
        custom_cfg: Option<&ProviderConfig>,
    ) -> ProviderInfo {
        let kind = custom_cfg
            .and_then(|c| c.kind)
            .or_else(|| desc.map(|d| d.kind))
            .unwrap_or(ProviderKind::Custom);

        let base_url = custom_cfg
            .and_then(|c| c.base_url.clone())
            .or_else(|| {
                if kind == ProviderKind::Anthropic {
                    std::env::var("ANTHROPIC_BASE_URL").ok()
                } else {
                    None
                }
            })
            .or_else(|| desc.map(|d| d.default_base_url.to_string()))
            .unwrap_or_default();

        let mut env_vars: Vec<String> = desc
            .map(|d| d.env_vars.iter().map(|s| (*s).to_string()).collect())
            .unwrap_or_default();
        if let Some(env_name) = custom_cfg.and_then(|c| c.api_key_env.as_deref())
            && !env_vars.iter().any(|e| e == env_name)
        {
            env_vars.insert(0, env_name.to_string());
        }

        let needs_api_key = match desc {
            Some(d) => d.needs_api_key,
            None => custom_cfg.and_then(|c| c.api_key_env.as_deref()).is_some(),
        };

        let has_key = resolve_provider_key(desc, custom_cfg, &self.settings).is_some();
        let configured = if !needs_api_key {
            has_key || !base_url.is_empty()
        } else {
            has_key
        };

        let mut models: Vec<String> = Vec::new();
        if let Some(cfg) = custom_cfg {
            for m in &cfg.models {
                if !models.contains(m) {
                    models.push(m.clone());
                }
            }
        }
        if let Some(d) = desc {
            for m in d.sample_models {
                if !models.iter().any(|existing| existing == m) {
                    models.push((*m).to_string());
                }
            }
        }

        let default_model = custom_cfg
            .and_then(|c| c.default_model.clone())
            .or_else(|| models.first().cloned());

        ProviderInfo {
            id: id.to_string(),
            display_name: desc
                .map(|d| d.display_name.to_string())
                .unwrap_or_else(|| id.to_string()),
            kind,
            base_url,
            env_vars,
            needs_api_key,
            configured,
            is_custom: desc.is_none(),
            default_model,
            models,
        }
    }

    /// Construct a concrete streaming client for the given provider id.
    pub fn build_provider(
        &self,
        provider_id: &str,
        betas: Vec<String>,
    ) -> Result<AnyProvider, ProviderError> {
        let canonical = canonical_provider_id(provider_id);
        let desc = builtin_provider(&canonical);
        let custom_cfg = self.providers_file.get(&canonical);

        if desc.is_none() && custom_cfg.is_none() {
            return Err(ProviderError::Unsupported(provider_id.to_string()));
        }

        let kind = custom_cfg
            .and_then(|c| c.kind)
            .or_else(|| desc.map(|d| d.kind))
            .unwrap_or(ProviderKind::Custom);

        let base_url = custom_cfg
            .and_then(|c| c.base_url.clone())
            .or_else(|| desc.map(|d| d.default_base_url.to_string()));

        let headers: BTreeMap<String, String> =
            custom_cfg.map(|c| c.headers.clone()).unwrap_or_default();

        let key = resolve_provider_key(desc, custom_cfg, &self.settings);

        let checked_label = || {
            let mut vars: Vec<String> = desc
                .map(|d| d.env_vars.iter().map(|s| (*s).to_string()).collect())
                .unwrap_or_default();
            if let Some(env_name) = custom_cfg.and_then(|c| c.api_key_env.as_deref()) {
                vars.insert(0, env_name.to_string());
            }
            if kind == ProviderKind::Anthropic {
                vars.push("ANTHROPIC_AUTH_TOKEN".to_string());
                vars.push("~/.config/kraut/key".to_string());
                vars.push("~/.config/mini-cc/key".to_string());
                vars.push("apiKeyHelper".to_string());
            }
            if vars.is_empty() {
                format!("providers.json['{canonical}'].api_key")
            } else {
                vars.join(", ")
            }
        };

        match kind {
            ProviderKind::Anthropic => {
                let api_key = key.ok_or_else(|| ProviderError::MissingApiKey {
                    provider: canonical.clone(),
                    checked: checked_label(),
                })?;
                let auth_token = resolve_anthropic_auth_token(&self.settings);
                let bearer_auth = custom_cfg
                    .and_then(|c| c.bearer_auth)
                    .unwrap_or_else(|| auth_token.as_deref() == Some(api_key.as_str()));
                let provider = AnthropicProvider::new(
                    api_key,
                    custom_cfg.and_then(|c| c.base_url.clone()),
                    betas,
                    bearer_auth,
                    headers,
                )
                .with_provider_id(canonical);
                Ok(AnyProvider::Anthropic(provider))
            }
            ProviderKind::Gemini => {
                let api_key = key.ok_or_else(|| ProviderError::MissingApiKey {
                    provider: canonical.clone(),
                    checked: checked_label(),
                })?;
                let provider = GeminiProvider::new(api_key, base_url, headers);
                Ok(AnyProvider::Gemini(provider))
            }
            ProviderKind::Bedrock => {
                if let Some(custom_base) = custom_cfg.and_then(|c| c.base_url.clone()) {
                    let provider = OpenAiCompatProvider::new(
                        canonical,
                        custom_base,
                        key,
                        headers,
                        custom_cfg.and_then(|c| c.bearer_auth),
                    );
                    Ok(AnyProvider::OpenAiCompat(provider))
                } else if let Some(auth) = BedrockAuth::from_env(key) {
                    let region = resolve_bedrock_region();
                    Ok(AnyProvider::Bedrock(BedrockProvider::new(
                        region, auth, headers,
                    )))
                } else {
                    Err(ProviderError::MissingApiKey {
                        provider: canonical,
                        checked: "AWS_BEARER_TOKEN_BEDROCK, AWS_ACCESS_KEY_ID+AWS_SECRET_ACCESS_KEY, or proxy base_url in ~/.kraut/providers.json".into(),
                    })
                }
            }
            ProviderKind::Vertex => {
                if let Some(custom_base) = custom_cfg.and_then(|c| c.base_url.clone()) {
                    let provider = OpenAiCompatProvider::new(
                        canonical,
                        custom_base,
                        key,
                        headers,
                        custom_cfg.and_then(|c| c.bearer_auth),
                    );
                    Ok(AnyProvider::OpenAiCompat(provider))
                } else {
                    Err(ProviderError::Unsupported(format!(
                        "{canonical} requires a custom OpenAI-compatible proxy base_url in ~/.kraut/providers.json"
                    )))
                }
            }
            ProviderKind::OpenAi
            | ProviderKind::OpenRouter
            | ProviderKind::Groq
            | ProviderKind::DeepSeek
            | ProviderKind::Mistral
            | ProviderKind::XAi
            | ProviderKind::Together
            | ProviderKind::Ollama
            | ProviderKind::LmStudio
            | ProviderKind::HuggingFace
            | ProviderKind::Azure
            | ProviderKind::Custom => {
                let needs_key = match desc {
                    Some(d) => d.needs_api_key,
                    None => custom_cfg.and_then(|c| c.api_key_env.as_deref()).is_some(),
                };
                if needs_key && key.is_none() {
                    let checked = checked_label();
                    return Err(ProviderError::MissingApiKey {
                        provider: canonical,
                        checked,
                    });
                }
                let url = base_url.ok_or_else(|| {
                    ProviderError::Config(format!(
                        "provider '{canonical}' has no base_url configured"
                    ))
                })?;
                let provider = OpenAiCompatProvider::new(
                    canonical,
                    url,
                    key,
                    headers,
                    custom_cfg.and_then(|c| c.bearer_auth),
                );
                Ok(AnyProvider::OpenAiCompat(provider))
            }
        }
    }

    /// Resolve a `provider/model` spec and construct the matching provider client.
    pub fn resolve(
        &self,
        raw_model: &str,
        betas: Vec<String>,
    ) -> Result<(AnyProvider, String), ProviderError> {
        let (provider_id, model_id) = self.resolve_spec(raw_model);
        let provider = self.build_provider(&provider_id, betas)?;
        Ok((provider, model_id))
    }
}
