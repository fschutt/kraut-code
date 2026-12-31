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

pub mod agent;
pub mod anthropic;
pub mod auto_router;
pub mod azci_bridge;
pub mod azlin_backup;
pub mod bg;
pub mod cactus;
pub mod checkpoint;
pub mod decision;
pub mod dedup;
pub mod docs;
pub mod freeze;
pub mod git_backup;
pub mod hooks;
pub mod local_engine;
pub mod mcp_runtime;
pub mod model_profile;
pub mod modes;
pub mod office;
pub mod output;
pub mod permissions;
pub mod plugins;
pub mod pqc_signing;
pub mod pricing;
pub mod pricing_cache;
pub mod providers;
pub mod remote_control;
pub mod sandbox;
pub mod session;
pub mod sessions_hub;
pub mod slash;
pub mod subagents;
pub mod tag_parser;
pub mod tools;
pub mod types;
pub mod updater;
pub mod usage_log;
pub mod venice_web3;
pub mod worktree;
pub mod x402_budget;

pub use agent::{
    AgentConfig, AgentHandle, build_system_prompt, extract_rate_limit_reset,
    format_api_error_one_line, is_rate_limit_error, run_agent_turn, suggest_next_prompt,
};
pub use auto_router::{
    AutoRouteDecision, MODEL_RANKINGS, ModelRanking, TaskComplexity, build_accessible_pool,
    classify_task, detect_ollama_installed_models, format_rankings_table, is_auto_all,
    is_local_spec, parse_auto_pool, rank_model, select_from_pool,
};
pub use azci_bridge::{
    AzciActionKind, AzciActionPrompt, AzciNetworkChoice, DoorEndpoint, DoorHandle, RunEngine,
    RunOutcome, RunTarget, classify_azci_error, classify_run_target, detect_azci_network,
    detect_wasmer_bin, discover_ci_workflows, discover_secrets_stores,
    dispatch_cli as azci_dispatch_cli, ensure_door_for_policy, flush_live_door_refused,
    has_cached_wasmer_bash, open_door_proxy, open_door_proxy_if_needed,
    run_azci_via_self_streaming, run_azci_via_self_streaming_with_policy,
    run_local_sandboxed_streaming, run_local_sandboxed_streaming_cancelable,
};
pub use azlin_backup::{
    AzlinBackupStatus, KEYRING_AZLIN_SESSION, azlin_backup_status, load_azlin_session,
    resolve_azlin_bucket, resolve_azlin_s3_endpoint, upload_archive_to_azlin_drive,
};
pub use bg::{
    BgAgentRecord, BgManager, BgStatus, default_max_concurrent_subagents, pause_process_pid,
    resolve_max_concurrent_subagents, resume_process_pid,
};
pub use cactus::{
    ClassifierVerdict, classify_prompt_default, find_cactus_binary, parse_cactus_verdict_json,
};
pub use checkpoint::{CheckpointManager, FileSnapshot, TurnCheckpoint};
pub use decision::{
    DecisionScore, KEV_06B_COMMIT, KEV_06B_Q4_FILES, KEV_06B_Q4F16_FILES, KEV_06B_REPO,
    KEV_MAX_STATE_CHARS, PinnedModelFile, RoutingProfile, ask_kev_binary, check_command_risk,
    check_prompt_injection_risk, download_kev_q4_to_runtime, find_kev_binary,
    format_kev_examples_first, is_kev_downloaded, kev_runtime_dir, routing_profile_path,
};
pub use dedup::ReadDedupCache;
pub use docs::{BUILTIN_DOCS, BuiltinDoc, find_builtin_doc};
#[cfg(target_os = "linux")]
pub use freeze::try_cgroup_freeze;
pub use freeze::{FrozenManager, FrozenSnapshot};
pub use git_backup::{
    DetectedGitHost, GitBackupProgress, GitBackupReport, GitHost, backup_sessions_to_git,
    backup_sessions_to_git_with_progress, detect_git_hosts, ensure_private_backup_repo,
};
pub use local_engine::{
    DiscoveredLocalModel, EngineProgress, HardwareInfo, LocalServerState, detect_hardware,
    discover_local_models, ensure_hf_server, ensure_local_path_server, format_diagnostics,
    install_local_runtime, resolve_hf_model, resolve_local_model_path, runtime_dir, server_status,
    stop_server,
};
pub use mcp_runtime::{McpRuntime, McpServerStatus, McpToolSpec, format_mcp_tool_name};
pub use model_profile::{ModelHarnessProfile, profile_for_model};
pub use modes::{
    ContextBreakdown, OutputStyle, ProactivityMode, ThinkingDisplay, ThinkingMode,
    compact_messages_summary, compute_context_breakdown, next_effort_level, next_permission_mode,
    permission_mode_glyph, permission_mode_label,
};
pub use office::{
    HtmlToPdfFn, docx_bytes_to_markdown, html_to_markdown, html_to_pdf_bytes, is_html_path,
    is_office_path, read_office_as_markdown, register_html_to_pdf_fn, write_html_to_pdf,
    write_markdown_to_docx, xlsx_bytes_to_markdown,
};
pub use output::{
    build_json_result_envelope, compile_and_validate_json_schema, format_stream_json_event,
    parse_autocompact_window, parse_file_specs, parse_stream_json_user_line,
};
pub use permissions::{PermissionDecision, PermissionEngine};
pub use plugins::{
    LoadedPlugin, PluginMarkdownItem, discover_external_skills, extract_plugin_zip,
    fetch_plugin_urls, load_plugins,
};
pub use pqc_signing::{
    KEY_STATEMENT_DOMAIN, KEYRING_ROOT_ACCOUNT, PQC_ROOT_PUBLIC_KEYS, PqcReleaseManifest,
    PqcSignedReleaseInfo, RELEASE_ARTIFACT_DOMAIN, RELEASE_STATEMENT_DOMAIN,
    generate_pqc_root_keypair, generate_pqc_signing_keypair, hex_decode_bytes, hex_encode_bytes,
    sign_pqc_key_statement, sign_pqc_release_artifact, verify_pqc_manifest_file,
    verify_pqc_release_chain, write_secret_file,
};
pub use pricing::{ModelPricing, estimate_cost_usd, estimate_tokens, lookup_pricing};
pub use pricing_cache::{
    CachedModelRate, PricingCacheFile, is_cache_fresh, load_pricing_cache, lookup_pricing_cached,
    parse_models_dev_json, pricing_cache_path, refresh_pricing_cache,
};
pub use providers::{
    AnyProvider, ProviderError, ProviderInfo, ProviderRegistry, StreamDelta, StreamRequest,
    StreamResponse,
};
pub use remote_control::{
    ALPN as COMPANION_ALPN, CompanionFrame, CompanionHostEvent, CompanionHostState, DecodeError,
    KRAUT_ALPN, MAGIC as COMPANION_MAGIC, OFFER_PREFIX, OsEntropy, PairingOffer, QR_MAX_BYTES,
    QrCode, QrError, RelaySpec, RemoteSessionSummary, WIRE_VERSION as COMPANION_WIRE_VERSION,
    companion_state_path, confirmation_code, decode_frame, encode_frame, format_code,
    generate_pairing_offer, proof as pairing_proof, render_qr_half_blocks, save_pairing_offer,
    tag as companion_tag, verify_proof as verify_pairing_proof,
};
pub use sandbox::{
    AccessNeed, AccessNeedKind, NetworkAccess, OverlayPaths, SandboxBackend, SandboxMode,
    SandboxPolicy, SandboxStatus, SandboxedCommandSpec, active_policy,
    build_sandboxed_command_spec, build_sandboxed_shell, build_sandboxed_shell_with_policy,
    build_sandboxed_shell_with_proxy_env, build_sandboxed_std_shell_with_policy,
    build_seatbelt_profile, build_seatbelt_profile_with_policy, bwrap_supports_overlay,
    clear_access_needs, clear_active_policy, current_sandbox_mode, detect_backend,
    effective_policy, find_in_path, format_shell_limits_note, list_access_needs, overlay_apply,
    overlay_discard, overlay_export_path, overlay_import_path, overlay_modified_files,
    pending_access_needs_count, prepare_overlay, prescan_shell_command, record_access_need,
    resolve_access_need, sandbox_network_caveat, scan_stderr_for_denials, secret_env_vars,
    secret_paths_to_hide, set_active_policy, set_sandbox_mode, status as sandbox_status,
    update_active_policy,
};
pub use session::{SessionEntry, SessionMeta, SessionStore, SessionSummary};
pub use sessions_hub::{
    ArchiveReport, DiskOverview, ParsedSessionBlock, ParsedSessionPreview, SessionSource,
    UnifiedSession, archive_sessions_to_zip, archive_sessions_with_report, compute_disk_overview,
    default_archive_dir, filter_and_sort_oldest_first, format_bytes, parse_iso_date_utc,
    path_disk_usage, read_session_parsed, read_session_preview, scan_all_sessions,
};
pub use slash::{
    ModalKind, SlashAction, SlashCategory, SlashCommandDef, all_commands, complete_commands,
    find_command, parse_slash_input, skill_prompt_for,
};
pub use subagents::{CustomAgentDef, load_custom_agents, resolve_active_agent};
pub use tag_parser::{
    build_text_tool_instructions, needs_text_tool_prompt, normalize_response_blocks,
    parse_raw_assistant_text,
};
pub use tools::{current_max_concurrent_subagents, set_max_concurrent_subagents};
pub use types::{
    AgentEvent, ContentBlock, Message, PermissionRequest, PermissionResponse, Role, ToolResult,
    Usage,
};
pub use updater::{
    APP_ID as UPDATE_APP_ID, CHECK_COOLDOWN_SECS, DEFAULT_REPO as UPDATE_DEFAULT_REPO, InstallKind,
    ROOT_PUBLIC_KEYS, ReleaseManifest, ReleaseStatement, SignedReleaseInfo, SigningKeyStatement,
    UpdateCheckResult, UpdateState, VerifyExpect, atomic_swap_binary, auto_update_disabled_by_env,
    background_check_if_due, check_latest_release, compare_versions, current_platform,
    current_target_triple, download_to_file, extract_kraut_binary, fetch_text_optional,
    parse_release_statement, parse_signing_key_statement, program_sha384, rollback_binary,
    safe_version, sha256_file_hex, sha384_file_hex, staging_dir, verify_manifest_file,
    verify_release_chain, verify_sha256_pin, verify_sha384_pin,
};
pub use usage_log::{
    ModelUsageTotals, RetroFinding, RetroReport, UsageLog, UsageRecord, UsageSummary,
    analyze_retro_sessions, format_retro_report,
};
pub use venice_web3::{
    Web3KeyChallenge, mint_venice_web3_key, request_web3_key_challenge,
    sign_message_with_local_wallet,
};
pub use worktree::{
    WorktreeInfo, create_worktree, detect_pr_session_hint, launch_in_tmux, remove_worktree,
};
pub use x402_budget::{
    BRAVE_X402_QUERY_MICROS, DEFAULT_MONTHLY_CAP_MICROS, DEFAULT_PER_QUERY_CAP_MICROS,
    X402BudgetLedger, format_micros, parse_challenge_amount_micros, parse_usd_to_micros,
    x402_budget_path,
};

/// Installs the `ring`-backed `rustls` crypto provider once per process.
/// Required when `reqwest` uses `rustls-no-provider` (no `aws-lc-rs`).
pub fn ensure_tls_provider() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        // NOTE: `rustls` deprecates `ring::default_provider()` due to lacking PQ key exchange
        // (`X25519MLKEM768`). Kept here to avoid `aws-lc-sys` C/CMake bloat until a pure-Rust
        // PQ TLS provider is wired; `aws-lc-rs` can be swapped in if PQ TLS is prioritized over size.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
