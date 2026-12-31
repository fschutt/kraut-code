#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
    )
)]

pub mod keyring_store;
pub mod mcp;
pub mod providers;
pub mod settings;
pub mod trust;

pub use keyring_store::{
    DiscoveredKey, KeyStatus, StoredKeyMeta, delete_api_key, delete_labeled_key,
    detect_provider_from_key, discover_loose_keys, get_api_key, import_loose_key, key_fingerprint,
    list_all_key_meta, list_configured_providers, list_keys_for_provider, mark_key_healthy,
    mark_key_stale, mask_key, prune_stale_keys, save_labeled_key, set_active_key, set_api_key,
};
pub use mcp::{McpConfig, McpServerConfig};
pub use providers::{
    BUILTIN_PROVIDERS, ProviderCategory, ProviderConfig, ProviderDescriptor, ProviderKind,
    ProviderMeta, ProvidersFile, builtin_provider, canonical_provider_id, describe_auth_source,
    extract_env_ref, parse_model_spec, parse_model_spec_with_custom, provider_meta,
    resolve_anthropic_auth_token, resolve_provider_key,
};
pub use settings::{
    EffortLevel, HookCommand, HooksConfig, NetworkPolicySettings, PermissionMode,
    PermissionsConfig, RagAdapterConfig, SandboxSettings, SearchSettings, SettingSource, Settings,
    discover_context_files, resolve_api_key, resolve_model_alias, save_user_patch,
    user_kraut_settings_path,
};
pub use trust::TrustStore;
