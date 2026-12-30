pub mod keyring_store;
pub mod mcp;
pub mod providers;
pub mod settings;
pub mod trust;

pub use keyring_store::{delete_api_key, get_api_key, list_configured_providers, set_api_key};
pub use mcp::{McpConfig, McpServerConfig};
pub use providers::{
    BUILTIN_PROVIDERS, ProviderCategory, ProviderConfig, ProviderDescriptor, ProviderKind,
    ProviderMeta, ProvidersFile, builtin_provider, canonical_provider_id, describe_auth_source,
    extract_env_ref, parse_model_spec, parse_model_spec_with_custom, provider_meta,
    resolve_anthropic_auth_token, resolve_provider_key,
};
pub use settings::{
    EffortLevel, HookCommand, HooksConfig, PermissionMode, PermissionsConfig, SettingSource,
    Settings, discover_context_files, resolve_api_key, resolve_model_alias, save_user_patch,
    user_kraut_settings_path,
};
pub use trust::TrustStore;
