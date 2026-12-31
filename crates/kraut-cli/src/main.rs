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

mod cli;
mod commands;
mod tui_v2;

use clap::Parser;
use cli::{Cli, InputFormat, OutputFormat, PermissionPromptTarget};
use kraut_config::{
    EffortLevel, McpConfig, PermissionMode, SettingSource, Settings, TrustStore,
    discover_context_files, resolve_model_alias,
};
use kraut_core::bg::BgManager;
use kraut_core::checkpoint::CheckpointManager;
use kraut_core::hooks::run_hooks;
use kraut_core::mcp_runtime::McpRuntime;
use kraut_core::modes::{OutputStyle, ProactivityMode, ThinkingDisplay, ThinkingMode};
use kraut_core::output::{
    build_json_result_envelope, compile_and_validate_json_schema, format_stream_json_event,
    parse_autocompact_window, parse_file_specs, parse_stream_json_user_line,
};
use kraut_core::plugins::{fetch_plugin_urls, load_plugins};
use kraut_core::providers::{AnyProvider, ProviderRegistry};
use kraut_core::session::SessionStore;
use kraut_core::slash::{all_commands, find_command, skill_prompt_for};
use kraut_core::subagents::{load_custom_agents, resolve_active_agent};
use kraut_core::tools::resolve_enabled_tools;
use kraut_core::worktree::{create_worktree, detect_pr_session_hint, launch_in_tmux};
use kraut_core::{
    AgentConfig, AgentEvent, Message, PermissionEngine, PermissionRequest, PermissionResponse,
    Role, Usage, build_system_prompt, compact_messages_summary, compute_context_breakdown,
    run_agent_turn,
};
use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc, oneshot};
use tui_v2::{
    ActiveModal, ArchiveRow, BackgroundItem, CheckpointItem, ContextStatItem, ContextStatKind,
    DiffLine, EffortLevelView, HelpTab, ItemStatus, KeyValueItem, OutputStyle as ViewOutputStyle,
    PermissionChoice, PermissionModeView, PermissionPromptState, PermissionRules,
    ProviderModelItem, SessionItem, SlashItem, ToolRunStatus, TranscriptEntry, TuiCommand,
    TuiEvent, TuiExit, TuiState, UsageStats,
};

fn main() -> std::process::ExitCode {
    kraut_core::ensure_tls_provider();
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("__azci")) {
        let azci_args: Vec<String> = std::env::args_os()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return match kraut_core::azci_bridge::dispatch_cli(&azci_args) {
            Ok(code) => std::process::ExitCode::from(code),
            Err(err) => {
                eprintln!("{err}");
                std::process::ExitCode::FAILURE
            }
        };
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("Error: {err:?}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match rt.block_on(run_main()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err:?}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run_main() -> anyhow::Result<()> {
    #[cfg(feature = "gui")]
    kraut_core::office::register_html_to_pdf_fn(kraut_gui::html_to_pdf_bytes);

    let cli = Cli::parse();

    if cli.debug.is_some()
        || cli.debug_file.is_some()
        || cli.undocumented.debug_to_stderr
        || cli.verbose
    {
        let filter = cli
            .debug
            .as_ref()
            .and_then(|o| o.as_deref())
            .unwrap_or(if cli.verbose { "info" } else { "warn" });
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .init();
    }

    let initial_cwd = std::env::current_dir()?;
    let sources = parse_setting_sources(
        cli.setting_sources.as_deref(),
        cli.restricted,
        cli.safe_mode,
    );
    let (mut settings, loaded_paths) =
        Settings::load_merged(&initial_cwd, &sources, cli.settings.as_deref())?;
    if let Some(mode) = settings
        .extra
        .get("search")
        .and_then(|v| v.get("provider"))
        .and_then(|v| v.as_str())
    {
        kraut_core::tools::set_search_provider(mode);
    }
    if let Some(search_cfg) = settings.search_settings() {
        kraut_core::tools::set_search_settings(search_cfg);
    }
    if let Some(ref sb) = settings.sandbox {
        let policy = kraut_core::SandboxPolicy::from_settings(sb, &initial_cwd);
        let sb_mode = policy.mode;
        kraut_core::set_active_policy(policy);
        kraut_core::set_sandbox_mode(sb_mode);
    } else if let Some(sb_mode) = settings
        .extra
        .get("sandbox")
        .and_then(|v| v.get("mode").or(Some(v)))
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<kraut_core::SandboxMode>().ok())
    {
        kraut_core::set_sandbox_mode(sb_mode);
    }
    if cli.restricted {
        kraut_core::set_sandbox_mode(kraut_core::SandboxMode::Strict);
    }

    if let Some(ref cmd) = cli.command {
        return commands::handle_subcommand(cmd, &initial_cwd, &settings, &loaded_paths, &cli)
            .await;
    }

    // Handle `--worktree` / `-w`, `--on-branch`, `--ref`, and optional `--tmux`.
    let mut cwd = initial_cwd.clone();
    let mut created_worktree: Option<PathBuf> = None;
    if let Some(ref wt_opt) = cli.worktree {
        let wt = create_worktree(
            &initial_cwd,
            wt_opt.as_deref(),
            cli.undocumented.git_ref.as_deref(),
            cli.undocumented.on_branch.as_deref(),
        )?;
        eprintln!(
            "Created worktree {} ({}) at {}",
            wt.name,
            wt.branch,
            wt.path.display()
        );
        if let Some(ref tmux_opt) = cli.tmux {
            let exe = std::env::current_exe()?;
            let mut cmd_args = vec![exe.display().to_string()];
            for a in std::env::args().skip(1) {
                if a == "--tmux"
                    || a.starts_with("--tmux=")
                    || a == "-w"
                    || a == "--worktree"
                    || a.starts_with("--worktree=")
                {
                    continue;
                }
                cmd_args.push(a);
            }
            let classic = matches!(tmux_opt.as_deref(), Some("classic"));
            launch_in_tmux(&wt.name, &wt.path, &cmd_args, classic)?;
            println!(
                "Launched tmux session '{}' in {}",
                wt.name,
                wt.path.display()
            );
            return Ok(());
        }
        cwd = wt.path.clone();
        created_worktree = Some(wt.path);
    }

    // Handle `--plugin-dir`, `--plugin-dir-no-mcp`, and `--plugin-url`.
    let mut all_plugin_dirs = cli.plugin_dir.clone();
    let skip_plugin_mcp = !cli.undocumented.plugin_dir_no_mcp.is_empty();
    all_plugin_dirs.extend(cli.undocumented.plugin_dir_no_mcp.clone());
    if !cli.safe_mode && !cli.plugin_url.is_empty() {
        let (fetched, fetch_warnings) = fetch_plugin_urls(&cli.plugin_url).await;
        for w in fetch_warnings {
            eprintln!("plugin warning: {w}");
        }
        all_plugin_dirs.extend(fetched);
    }
    let (loaded_plugins, plugin_warnings) = if cli.safe_mode {
        (Vec::new(), Vec::new())
    } else {
        load_plugins(&all_plugin_dirs, skip_plugin_mcp)
    };
    for w in &plugin_warnings {
        eprintln!("plugin warning: {w}");
    }
    for p in &loaded_plugins {
        for (ev, matchers) in &p.hooks {
            settings
                .hooks
                .entry(ev.clone())
                .or_default()
                .extend(matchers.clone());
        }
    }

    // Handle `--init`, `--init-only`, `--maintenance` hooks.
    if cli.undocumented.init || cli.undocumented.init_only || cli.undocumented.maintenance {
        let ev = if cli.undocumented.maintenance {
            "Maintenance"
        } else {
            "Setup"
        };
        let _ = run_hooks(&settings.hooks, ev, "", &serde_json::json!({})).await;
        if cli.undocumented.init_only {
            let _ = run_hooks(&settings.hooks, "SessionStart", "", &serde_json::json!({})).await;
            return Ok(());
        }
    }

    // Handle `--agents <json-or-file>` and `--agent <name>`.
    let custom_agents = load_custom_agents(cli.agents.as_deref())?;
    let active_agent = resolve_active_agent(
        &custom_agents,
        cli.agent.as_deref(),
        settings.agent.as_deref(),
    );

    let mut registry = ProviderRegistry::new(&cwd, settings.clone());

    let raw_model = match (
        &cli.provider,
        cli.model
            .as_deref()
            .or_else(|| active_agent.and_then(|a| a.model.as_deref())),
    ) {
        (Some(p), Some(m)) if !m.contains('/') && !m.contains(':') => format!("{p}:{m}"),
        (Some(p), None) => registry
            .default_model_for(p)
            .map(|dm| format!("{p}:{dm}"))
            .unwrap_or_else(|| p.clone()),
        (_, Some(m)) => m.to_string(),
        (None, None) => settings
            .model
            .clone()
            .or_else(|| registry.providers_file().default_model.clone())
            .unwrap_or_else(|| "sonnet".to_string()),
    };
    let direct_local_path = kraut_core::resolve_local_model_path(&raw_model);
    let auto_pool = if direct_local_path.is_some() {
        None
    } else if kraut_core::is_auto_all(&raw_model) {
        let ollama_models = kraut_core::detect_ollama_installed_models().await;
        let running_hf = kraut_core::server_status().map(|s| s.model);
        if let Some(state) = kraut_core::server_status() {
            registry.set_base_url_override("huggingface", state.base_url);
        }
        let pool = kraut_core::build_accessible_pool(
            &registry.list_providers(),
            &ollama_models,
            running_hf.as_deref(),
        );
        if pool.is_empty() { None } else { Some(pool) }
    } else {
        kraut_core::parse_auto_pool(&raw_model)
    };
    let effective_raw_model = auto_pool
        .as_ref()
        .and_then(|pool| pool.first())
        .map(String::as_str)
        .unwrap_or(&raw_model);
    let (mut provider_id, mut model_id) = if direct_local_path.is_some() {
        ("huggingface".to_string(), raw_model.clone())
    } else {
        registry.resolve_spec(effective_raw_model)
    };
    if let Some(ref local_path) = direct_local_path {
        match kraut_core::ensure_local_path_server(local_path, cli.auto_install, |ev| match ev {
            kraut_core::EngineProgress::Step { title } => eprintln!("[STEP] {title}"),
            kraut_core::EngineProgress::Diag { message } => eprintln!("[DIAG] {message}"),
            kraut_core::EngineProgress::Log { line } => eprintln!("  {line}"),
            kraut_core::EngineProgress::Ready { state } => {
                eprintln!(
                    "[READY] {} ({}) -> {}",
                    state.backend, state.model, state.base_url
                );
            }
        })
        .await
        {
            Ok(state) => {
                registry.set_base_url_override("huggingface", state.base_url);
                model_id = state.model;
            }
            Err(e) => {
                eprintln!("local engine warning: {e}");
            }
        }
    }
    if let Some(ref pool) = auto_pool
        && cli.verbose
    {
        eprintln!(
            "Auto-router pool active ({} models): {}",
            pool.len(),
            pool.join(", ")
        );
    }

    // If the user selected `hf:<model>`, start (or reuse) the built-in local inference engine.
    if provider_id == "huggingface" && direct_local_path.is_none() {
        let hw = kraut_core::detect_hardware();
        let resolved = kraut_core::resolve_hf_model(&model_id, &hw.gpu_branch);
        if cli.auto_install || kraut_core::server_status().is_none() {
            match kraut_core::ensure_hf_server(&model_id, cli.auto_install, |ev| match ev {
                kraut_core::EngineProgress::Step { title } => eprintln!("[STEP] {title}"),
                kraut_core::EngineProgress::Diag { message } => eprintln!("[DIAG] {message}"),
                kraut_core::EngineProgress::Log { line } => eprintln!("  {line}"),
                kraut_core::EngineProgress::Ready { state } => {
                    eprintln!(
                        "[READY] {} ({}) -> {}",
                        state.backend, state.model, state.base_url
                    );
                }
            })
            .await
            {
                Ok(state) => {
                    registry.set_base_url_override("huggingface", state.base_url);
                    model_id = state.model;
                }
                Err(e) => {
                    eprintln!("local engine warning: {e}");
                    model_id = resolved;
                }
            }
        } else if let Some(state) = kraut_core::server_status() {
            registry.set_base_url_override("huggingface", state.base_url);
            model_id = state.model;
        }
    }
    if cli.undocumented.include_unsupported_models && cli.verbose {
        eprintln!("Allowing unverified/custom model ID: {provider_id}/{model_id}");
    }
    if cli.allow_account_switch && cli.verbose {
        eprintln!("Account switch allowed on session resume.");
    }
    if let Some(ref tm) = cli.undocumented.teammate_mode
        && cli.verbose
    {
        eprintln!("Teammate mode: {tm}");
    }
    if (!cli.undocumented.channels.is_empty()
        || !cli
            .undocumented
            .dangerously_load_development_channels
            .is_empty())
        && cli.verbose
    {
        eprintln!(
            "Channel servers requested: {:?} {:?}",
            cli.undocumented.channels, cli.undocumented.dangerously_load_development_channels
        );
    }

    let mut effort = match cli
        .effort
        .as_deref()
        .or_else(|| active_agent.and_then(|a| a.effort.as_deref()))
    {
        Some(s) => s.parse::<EffortLevel>().map_err(anyhow::Error::msg)?,
        None => settings.effort_level.unwrap_or_default(),
    };

    let thinking_mode = match cli
        .undocumented
        .thinking
        .as_deref()
        .or(settings.thinking.as_deref())
    {
        Some(s) => s.parse::<ThinkingMode>().map_err(anyhow::Error::msg)?,
        None => ThinkingMode::Enabled,
    };

    let thinking_display = match cli
        .undocumented
        .thinking_display
        .as_deref()
        .or(settings.thinking_display.as_deref())
    {
        Some(s) => s.parse::<ThinkingDisplay>().map_err(anyhow::Error::msg)?,
        None => ThinkingDisplay::Summarized,
    };

    let proactivity = match cli.undocumented.proactivity.as_deref() {
        Some(s) => s.parse::<ProactivityMode>().map_err(anyhow::Error::msg)?,
        None => ProactivityMode::Default,
    };

    let fast_mode = match cli.undocumented.fast_mode.as_deref() {
        Some("on" | "true" | "1") => true,
        Some("off" | "false" | "0") => false,
        _ => settings.fast_mode.unwrap_or(false),
    };

    let autocompact_tokens = match cli.autocompact.as_deref() {
        Some(spec) => parse_autocompact_window(spec, 160_000).map_err(anyhow::Error::msg)?,
        None if settings.auto_compact_enabled == Some(true) => Some(160_000),
        None => None,
    };

    let mode = if cli.safely_skip_permissions && !cli.restricted {
        let mut policy = kraut_core::SandboxPolicy::locked_for_cwd(&cwd);
        if let Some(ref sb) = settings.sandbox {
            policy.azci_network = sb.azci_network.clone();
        }
        kraut_core::set_active_policy(policy);
        kraut_core::set_sandbox_mode(kraut_core::SandboxMode::Strict);
        PermissionMode::BypassPermissions
    } else if (cli.dangerously_skip_permissions || cli.allow_dangerously_skip_permissions)
        && cli.dangerously_skip_permissions
        && !cli.restricted
    {
        PermissionMode::BypassPermissions
    } else if let Some(m) = cli.permission_mode.as_deref() {
        let parsed = m.parse::<PermissionMode>().map_err(anyhow::Error::msg)?;
        if cli.restricted && parsed == PermissionMode::BypassPermissions {
            anyhow::bail!("--restricted refuses bypassPermissions");
        }
        parsed
    } else if cli.undocumented.enable_auto_mode {
        PermissionMode::Auto
    } else {
        settings
            .permissions
            .default_mode
            .unwrap_or(PermissionMode::Manual)
    };

    let fallback_models: Vec<String> = cli
        .fallback_model
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(resolve_model_alias)
                .collect()
        })
        .unwrap_or_default();

    let system_prompt = if let Some(p) = &cli.undocumented.system_prompt_file {
        Some(std::fs::read_to_string(p)?)
    } else {
        cli.system_prompt.clone()
    };
    let mut append_system_prompt = if let Some(p) = &cli.undocumented.append_system_prompt_file {
        Some(std::fs::read_to_string(p)?)
    } else {
        cli.append_system_prompt.clone()
    };
    if let Some(a) = active_agent
        && !a.prompt.trim().is_empty()
    {
        let mut s = append_system_prompt.unwrap_or_default();
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        s.push_str(&a.prompt);
        append_system_prompt = Some(s);
    }

    let append_subagent_system_prompt =
        if let Some(p) = &cli.undocumented.append_subagent_system_prompt_file {
            Some(std::fs::read_to_string(p)?)
        } else {
            cli.undocumented.append_subagent_system_prompt.clone()
        };

    let enabled_tools = if let Some(Some(agent_tools)) = active_agent.map(|a| a.tools.as_ref()) {
        agent_tools.clone()
    } else {
        resolve_enabled_tools(cli.tools.as_deref(), cli.restricted)
    };

    // Parse `--file <file_id:relative_path>` specs (informational context if present locally).
    let file_specs = parse_file_specs(&cli.file);
    if !file_specs.is_empty() && cli.verbose {
        eprintln!("Registered {} --file spec(s)", file_specs.len());
    }

    // Session resolution (--continue / --resume / --from-pr / --session-id)
    let mut frozen_restored: Option<kraut_core::FrozenSnapshot> = None;
    if !cli.continue_session
        && let Some(Some(spec)) = &cli.resume
        && let Some(snap) = kraut_core::FrozenManager::new().find(spec)
    {
        cwd = snap.cwd.clone();
        if let Some(ref p) = snap.provider_id {
            provider_id = p.clone();
        }
        if let Some(ref m) = snap.model {
            model_id = m.clone();
        }
        if let Some(e) = snap.effort {
            effort = e;
        }
        frozen_restored = Some(snap);
    }

    let session_id = if let Some(ref snap) = frozen_restored {
        Some(snap.session_id.clone())
    } else if cli.continue_session {
        SessionStore::latest_for_cwd(&cwd).map(|s| s.session_id)
    } else if let Some(r) = &cli.resume {
        r.as_deref()
            .and_then(|spec| {
                SessionStore::find_for_cwd(&cwd, spec)
                    .map(|s| s.session_id)
                    .or_else(|| Some(spec.to_string()))
            })
            .or_else(|| SessionStore::latest_for_cwd(&cwd).map(|s| s.session_id))
    } else if let Some(Some(pr_val)) = &cli.from_pr {
        detect_pr_session_hint(pr_val)
            .or_else(|| SessionStore::latest_for_cwd(&cwd).map(|s| s.session_id))
    } else {
        cli.session_id.clone()
    };

    let persist = !cli.no_session_persistence;
    let resume_store = SessionStore::new(&cwd, session_id.clone(), persist);
    let mut existing_messages = if let Some(snap) = frozen_restored {
        let msgs = if snap.messages.is_empty() {
            resume_store.load_messages()
        } else {
            snap.messages
        };
        let _ = kraut_core::FrozenManager::new().remove(&snap.id);
        msgs
    } else if session_id.is_some() {
        resume_store.load_messages()
    } else {
        Vec::new()
    };
    if let Some(n) = cli
        .undocumented
        .resume_session_at
        .as_deref()
        .and_then(|s| s.parse::<usize>().ok())
    {
        existing_messages.truncate(n);
    }
    if cli.undocumented.resume_drops_turn.is_some() && !existing_messages.is_empty() {
        existing_messages.pop();
    }

    let session = if cli.fork_session {
        SessionStore::new(&cwd, None, persist)
    } else {
        resume_store
    };

    // Handle `--rewind-files <id>` (restore files and exit).
    if let Some(ref target_id) = cli.undocumented.rewind_files {
        let mut cp = CheckpointManager::new(&session.session_id);
        cp.load()?;
        let restored = cp.rewind_to(target_id)?;
        let _ = cp.save();
        println!(
            "Rewound {} file(s) to checkpoint {target_id}.",
            restored.len()
        );
        for p in restored {
            println!("  ↺ {}", p.display());
        }
        return Ok(());
    }

    // Handle `--bg` / `--background`: spawn detached child process & return ID.
    if cli.background {
        let prompt = cli.prompt.clone().unwrap_or_default();
        if prompt.trim().is_empty() {
            anyhow::bail!("--bg requires a prompt argument");
        }
        let exe = std::env::current_exe()?;
        let mut bg_args = vec![
            "--print".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            format!("--session-id={}", session.session_id),
            format!("--model={provider_id}/{model_id}"),
            format!("--effort={effort}"),
        ];
        if cli.dangerously_skip_permissions {
            bg_args.push("--dangerously-skip-permissions".to_string());
        }
        bg_args.push(prompt.clone());
        let mgr = BgManager::new();
        let rec = mgr.spawn(
            &exe,
            &bg_args,
            &cwd,
            &session.session_id,
            cli.name.as_deref(),
            &prompt,
            Some(&format!("{provider_id}/{model_id}")),
            created_worktree.as_deref(),
        )?;
        println!("{}", rec.id);
        return Ok(());
    }

    // Connect live MCP servers via official `rmcp` SDK (unless `--safe-mode`).
    let mut mcp_cfg = McpConfig::load(&cwd, cli.strict_mcp_config, &cli.mcp_config);
    for p in &loaded_plugins {
        mcp_cfg.mcp_servers.extend(p.mcp_config.mcp_servers.clone());
    }
    let mcp_runtime = if cli.safe_mode || mcp_cfg.mcp_servers.is_empty() {
        McpRuntime::empty()
    } else {
        McpRuntime::connect_all(&mcp_cfg).await
    };
    let mcp_arc = Arc::new(mcp_runtime);

    let append_system_prompt = if let Some(ref schema) = cli.json_schema {
        let instruction = format!(
            "You MUST respond with ONLY a valid JSON value that strictly conforms to this JSON Schema:\n{schema}"
        );
        Some(match append_system_prompt {
            Some(prev) if !prev.trim().is_empty() => format!("{prev}\n\n{instruction}"),
            _ => instruction,
        })
    } else {
        append_system_prompt
    };

    let agent_cfg = AgentConfig {
        provider_id: provider_id.clone(),
        model: model_id.clone(),
        fallback_models,
        effort,
        thinking_mode,
        thinking_display,
        max_thinking_tokens: cli
            .undocumented
            .max_thinking_tokens
            .or(settings.max_thinking_tokens),
        task_budget: cli
            .undocumented
            .task_budget
            .and_then(|v| u32::try_from(v).ok())
            .or(settings.task_budget),
        fast_mode,
        brief: cli.brief,
        proactivity,
        advisor: cli.undocumented.advisor.clone(),
        plan_mode_instructions: cli.undocumented.plan_mode_instructions.clone(),
        output_style: OutputStyle::Default,
        cwd: cwd.clone(),
        add_dirs: cli.add_dir.clone(),
        system_prompt,
        append_system_prompt,
        append_subagent_system_prompt,
        permission_prompt_tool: cli.undocumented.permission_prompt_tool.clone(),
        exclude_dynamic_system_prompt_sections: cli.exclude_dynamic_system_prompt_sections,
        system_prompt_snapshot: !matches!(cli.system_prompt_snapshot.as_deref(), Some("off")),
        autocompact_tokens,
        include_hook_events: cli.include_hook_events,
        enabled_tools,
        max_turns: cli.max_turns,
        max_budget_usd: cli.max_budget_usd,
        bare: cli.bare || cli.safe_mode,
        restricted: cli.restricted,
        betas: cli.betas.clone(),
        cache_ttl: cli.cache_ttl.clone(),
        auto_pool,
        hooks: if cli.bare || cli.safe_mode {
            Default::default()
        } else {
            settings.hooks.clone()
        },
    };

    let permissions = PermissionEngine::new(
        mode,
        &settings.permissions,
        &cli.allowed_tools,
        &cli.disallowed_tools,
        cli.restricted,
    );

    if cli.print {
        let mut agent_cfg = agent_cfg;
        let mut active_provider_id = provider_id.clone();
        let res = if cli.input_format == InputFormat::StreamJson {
            run_headless_stream_json_stdin(
                &registry,
                cli.betas.clone(),
                agent_cfg,
                existing_messages,
                permissions,
                session,
                &mcp_arc,
                cli.output_format,
                cli.replay_user_messages,
                cli.include_partial_messages,
                cli.json_schema.as_deref(),
            )
            .await
        } else {
            let mut prompt = cli.prompt.clone().unwrap_or_default();
            if prompt.is_empty() {
                std::io::stdin().read_to_string(&mut prompt)?;
            }
            let prompt = prompt.trim().to_string();
            if prompt.is_empty() {
                anyhow::bail!("--print requires a prompt argument or stdin input");
            }
            if let Some(pool) = agent_cfg.auto_pool.take() {
                let decision =
                    kraut_core::auto_router::select_from_pool_async(&pool, &prompt).await;
                let (pid, mid) = registry.resolve_spec(&decision.chosen_spec);
                if cli.verbose || cli.output_format == OutputFormat::Text {
                    eprintln!(
                        "auto-router: {} -> {pid}:{mid} · effort={} ({})",
                        decision.complexity, decision.effort, decision.reason
                    );
                }
                active_provider_id = pid.clone();
                agent_cfg.provider_id = pid;
                agent_cfg.model = mid;
                agent_cfg.effort = decision.effort;
            }
            let provider = registry.build_provider(&active_provider_id, cli.betas.clone())?;
            run_headless(
                provider,
                agent_cfg,
                existing_messages,
                permissions,
                session,
                &mcp_arc,
                prompt,
                cli.output_format,
                cli.json_schema.as_deref(),
                cli.permission_prompts,
                cli.prompt_suggestions.is_some()
                    && !matches!(
                        cli.prompt_suggestions.as_ref().and_then(|o| o.as_deref()),
                        Some("false" | "0" | "no" | "off")
                    ),
                cli.forward_subagent_text,
            )
            .await
        };
        return res;
    }

    // Trust dialog check (matches Claude Code behavior).
    let trust_store = TrustStore::load();
    let show_sandbox_config = cli.safely_skip_permissions && !cli.restricted;
    let show_trust_dialog = !cli.dangerously_skip_permissions
        && !show_sandbox_config
        && !cli.internal.ignore_persisted_trust
        && !trust_store.is_trusted(&cwd);

    run_interactive_tui(
        registry,
        settings,
        loaded_paths,
        cli.strict_mcp_config,
        cli.mcp_config.clone(),
        mcp_arc,
        loaded_plugins,
        agent_cfg,
        existing_messages,
        permissions,
        session,
        trust_store,
        show_trust_dialog,
        show_sandbox_config,
        cli.prompt,
        cli.undocumented.prefill,
        cli.disable_slash_commands,
        cli.ax_screen_reader,
        cli.undocumented
            .watch_artifact
            .as_deref()
            .map(PathBuf::from),
        cli.undocumented.watch_artifact_no_autoreact,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_headless(
    provider: AnyProvider,
    cfg: AgentConfig,
    mut messages: Vec<Message>,
    mut permissions: PermissionEngine,
    session: SessionStore,
    mcp: &McpRuntime,
    prompt: String,
    output_format: OutputFormat,
    json_schema: Option<&str>,
    _permission_prompts: PermissionPromptTarget,
    emit_prompt_suggestions: bool,
    forward_subagent_text: bool,
) -> anyhow::Result<()> {
    let mut checkpoints = CheckpointManager::new(&session.session_id);
    let _ = checkpoints.load();

    let started_at = std::time::Instant::now();
    let (tx, mut rx) = mpsc::unbounded_channel::<AgentEvent>();
    let _ = tx.send(AgentEvent::SessionStarted {
        session_id: session.session_id.clone(),
        model: format!("{}/{}", cfg.provider_id, cfg.model),
    });

    let stream_sid = session.session_id.clone();
    let stream_model = cfg.model.clone();
    let collector = tokio::spawn(async move {
        let mut full_text = String::new();
        let mut cost = 0.0_f64;
        let mut stop_reason: Option<String> = None;
        while let Some(ev) = rx.recv().await {
            if let AgentEvent::TextDelta { ref text } = ev {
                full_text.push_str(text);
            }
            if let AgentEvent::TurnComplete {
                stop_reason: ref sr,
                cost_usd,
            } = ev
            {
                stop_reason = sr.clone();
                cost = cost_usd;
            }
            match output_format {
                OutputFormat::StreamJson => {
                    if let Some(obj) = format_stream_json_event(
                        &ev,
                        &stream_sid,
                        &stream_model,
                        &full_text,
                        forward_subagent_text,
                    ) && let Ok(line) = serde_json::to_string(&obj)
                    {
                        println!("{line}");
                    }
                }
                OutputFormat::Text => match ev {
                    AgentEvent::TextDelta { text } => print!("{text}"),
                    AgentEvent::TurnComplete { stop_reason, .. }
                        if stop_reason.as_deref() == Some("max_turns") =>
                    {
                        eprintln!("(stopped: max_turns reached)");
                    }
                    _ => {}
                },
                OutputFormat::Json => {}
            }
        }
        if output_format == OutputFormat::Text && !full_text.is_empty() {
            println!();
        }
        (full_text, cost, stop_reason)
    });

    let usage = run_agent_turn(
        &provider,
        &cfg,
        &mut messages,
        &mut permissions,
        &session,
        Some(mcp),
        Some(&mut checkpoints),
        prompt,
        tx,
        None::<fn(_) -> oneshot::Receiver<_>>,
    )
    .await?;

    let (full_text, cost, stop_reason) = collector.await?;
    let duration_ms = u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    if emit_prompt_suggestions
        && output_format == OutputFormat::StreamJson
        && let Some(suggestion) = kraut_core::suggest_next_prompt(&provider, &cfg, &full_text).await
    {
        println!(
            "{}",
            serde_json::json!({
                "type": "prompt_suggestion",
                "suggestion": suggestion,
            })
        );
    }
    let validated = if let Some(schema) = json_schema {
        Some(compile_and_validate_json_schema(schema, &full_text).map_err(anyhow::Error::msg)?)
    } else {
        None
    };

    if output_format == OutputFormat::Json {
        let envelope = build_json_result_envelope(
            &session.session_id,
            &cfg.provider_id,
            &cfg.model,
            &full_text,
            validated,
            &usage,
            cost,
            duration_ms,
            1,
            stop_reason.as_deref(),
            false,
        );
        println!("{}", serde_json::to_string_pretty(&envelope)?);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_headless_stream_json_stdin(
    registry: &ProviderRegistry,
    betas: Vec<String>,
    base_cfg: AgentConfig,
    mut messages: Vec<Message>,
    mut permissions: PermissionEngine,
    session: SessionStore,
    mcp: &McpRuntime,
    output_format: OutputFormat,
    replay_user_messages: bool,
    include_partial_messages: bool,
    json_schema: Option<&str>,
) -> anyhow::Result<()> {
    let mut checkpoints = CheckpointManager::new(&session.session_id);
    let _ = checkpoints.load();
    let stdin = std::io::stdin();
    for line_res in stdin.lock().lines() {
        let line = line_res?;
        let Some(prompt) = parse_stream_json_user_line(&line) else {
            continue;
        };
        if replay_user_messages {
            println!(
                "{}",
                serde_json::json!({
                    "type": "user_ack",
                    "prompt": prompt,
                })
            );
        }
        let mut turn_cfg = base_cfg.clone();
        if let Some(pool) = turn_cfg.auto_pool.take() {
            let decision = kraut_core::auto_router::select_from_pool_async(&pool, &prompt).await;
            let (pid, mid) = registry.resolve_spec(&decision.chosen_spec);
            turn_cfg.provider_id = pid;
            turn_cfg.model = mid;
            turn_cfg.effort = decision.effort;
        }
        let provider = registry.build_provider(&turn_cfg.provider_id, betas.clone())?;
        let turn_started = std::time::Instant::now();
        let (tx, mut rx) = mpsc::unbounded_channel::<AgentEvent>();
        let stream_sid = session.session_id.clone();
        let stream_model = turn_cfg.model.clone();
        let printer = tokio::spawn(async move {
            let mut text_buf = String::new();
            let mut cost = 0.0_f64;
            let mut stop_reason: Option<String> = None;
            while let Some(ev) = rx.recv().await {
                match &ev {
                    AgentEvent::TextDelta { text } => {
                        text_buf.push_str(text);
                        if output_format == OutputFormat::Text {
                            print!("{text}");
                        }
                        if !include_partial_messages && output_format == OutputFormat::StreamJson {
                            continue;
                        }
                    }
                    AgentEvent::TurnComplete {
                        stop_reason: sr,
                        cost_usd,
                    } => {
                        stop_reason = sr.clone();
                        cost = *cost_usd;
                    }
                    AgentEvent::Error { message } if output_format != OutputFormat::StreamJson => {
                        eprintln!("error: {message}");
                    }
                    _ => {}
                }
                if output_format == OutputFormat::StreamJson
                    && let Some(obj) =
                        format_stream_json_event(&ev, &stream_sid, &stream_model, &text_buf, false)
                    && let Ok(j) = serde_json::to_string(&obj)
                {
                    println!("{j}");
                }
            }
            if output_format == OutputFormat::Text && !text_buf.is_empty() {
                println!();
            }
            (text_buf, cost, stop_reason)
        });
        let usage = run_agent_turn(
            &provider,
            &turn_cfg,
            &mut messages,
            &mut permissions,
            &session,
            Some(mcp),
            Some(&mut checkpoints),
            prompt,
            tx,
            None::<fn(_) -> oneshot::Receiver<_>>,
        )
        .await?;
        let (text, cost, stop_reason) = printer.await?;
        let duration_ms = u64::try_from(turn_started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let validated = if let Some(schema) = json_schema {
            Some(compile_and_validate_json_schema(schema, &text).map_err(anyhow::Error::msg)?)
        } else {
            None
        };
        if output_format == OutputFormat::Json {
            let envelope = build_json_result_envelope(
                &session.session_id,
                &turn_cfg.provider_id,
                &turn_cfg.model,
                &text,
                validated,
                &usage,
                cost,
                duration_ms,
                1,
                stop_reason.as_deref(),
                false,
            );
            println!("{}", serde_json::to_string_pretty(&envelope)?);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_interactive_tui(
    registry: ProviderRegistry,
    settings: Settings,
    loaded_paths: Vec<PathBuf>,
    strict_mcp: bool,
    mcp_configs: Vec<String>,
    mcp_runtime: Arc<McpRuntime>,
    loaded_plugins: Vec<kraut_core::LoadedPlugin>,
    agent_cfg: AgentConfig,
    existing_messages: Vec<Message>,
    permissions: PermissionEngine,
    session: SessionStore,
    mut trust_store: TrustStore,
    show_trust_dialog: bool,
    show_sandbox_config: bool,
    initial_prompt: Option<String>,
    prefill: Option<String>,
    disable_slash_commands: bool,
    ax_screen_reader: bool,
    watch_artifact: Option<PathBuf>,
    watch_artifact_no_autoreact: bool,
) -> anyhow::Result<()> {
    let cwd_display = shorten_home(&agent_cfg.cwd);
    let mode = permissions.mode();

    let mut initial_state = TuiState::new(
        agent_cfg.cwd.display().to_string(),
        cwd_display,
        agent_cfg.model.clone(),
        provider_display_name(&registry, &agent_cfg.provider_id),
        show_trust_dialog,
    );
    initial_state.effort = to_effort_view(agent_cfg.effort);
    initial_state.mode = to_mode_view(mode);
    initial_state.session_id = session.session_id.clone();
    initial_state.config.fast_mode = agent_cfg.fast_mode;
    initial_state.show_mascot = settings.show_mascot.unwrap_or(false);
    if show_sandbox_config {
        let mut policy = kraut_core::effective_policy(&agent_cfg.cwd);
        if let Some(ref sb) = settings.sandbox {
            policy.azci_network = sb.azci_network.clone();
        }
        initial_state.phase = tui_v2::ScreenPhase::SandboxConfig {
            policy: Box::new(policy),
            selected: 0,
            editing: None,
        };
    }
    initial_state.sandbox_policy = kraut_core::effective_policy(&agent_cfg.cwd);
    initial_state.detected_secrets_stores = kraut_core::discover_secrets_stores();
    let initial_needs = kraut_core::list_access_needs();
    initial_state.pending_access_needs =
        initial_needs.iter().filter(|n| n.allowed.is_none()).count();
    initial_state.last_prompted_need_id = initial_needs
        .iter()
        .filter(|n| n.allowed.is_none())
        .map(|n| n.id)
        .max()
        .unwrap_or(0);
    if let Some(ref t) = settings.theme
        && let Ok(parsed) = t.parse::<tui_v2::ThemeId>()
    {
        initial_state.config.theme = parsed;
    }
    if ax_screen_reader {
        initial_state.config.theme = tui_v2::ThemeId::Ansi;
    }
    initial_state.slash_commands = if disable_slash_commands {
        Vec::new()
    } else {
        build_slash_items(&loaded_plugins, &agent_cfg.cwd)
    };
    initial_state.models = build_model_items(&registry);
    initial_state.permission_rules = PermissionRules {
        allow: settings.permissions.allow.clone(),
        deny: settings.permissions.deny.clone(),
        ask: settings.permissions.ask.clone(),
    };
    initial_state.sessions = build_session_items(&agent_cfg.cwd);
    initial_state.max_concurrent_subagents =
        kraut_core::resolve_max_concurrent_subagents(settings.max_concurrent_subagents);
    kraut_core::set_max_concurrent_subagents(initial_state.max_concurrent_subagents);
    initial_state.background_items = build_background_items(&agent_cfg.cwd);
    if let Some(pf) = prefill {
        initial_state.set_input(pf);
    }
    let kev_pref = settings
        .extra
        .get("autoRouter")
        .and_then(|v| v.get("kevOptIn"))
        .and_then(|v| v.as_str());
    if !show_trust_dialog
        && agent_cfg.auto_pool.is_some()
        && kev_pref.is_none()
        && kraut_core::find_kev_binary().is_none()
        && !kraut_core::is_kev_downloaded()
    {
        initial_state.active_modal = Some(ActiveModal::KevOptInModal {
            selected: 0,
            status: None,
        });
    }
    for m in &existing_messages {
        let txt = m.text();
        if !txt.trim().is_empty() {
            match m.role {
                Role::User => initial_state.entries.push(TranscriptEntry::User(txt)),
                Role::Assistant => initial_state.entries.push(TranscriptEntry::Assistant(txt)),
            }
        }
    }

    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<TuiCommand>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<TuiEvent>();

    let registry = Arc::new(registry);
    let cfg = Arc::new(Mutex::new(agent_cfg));
    let messages = Arc::new(Mutex::new(existing_messages));
    let permissions = Arc::new(Mutex::new(permissions));
    let session = Arc::new(Mutex::new(Arc::new(session)));
    let checkpoints = Arc::new(Mutex::new({
        let sid = session.lock().await.session_id.clone();
        let mut cp = CheckpointManager::new(&sid);
        let _ = cp.load();
        cp
    }));
    let pending_perms: Arc<Mutex<HashMap<String, oneshot::Sender<PermissionResponse>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let active_turn: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
    let usage_total = Arc::new(Mutex::new(Usage::default()));
    let turn_count = Arc::new(Mutex::new(0_u64));
    let last_overlay_files: Arc<std::sync::Mutex<Vec<String>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let last_overlay: Arc<std::sync::Mutex<Option<kraut_core::OverlayPaths>>> =
        Arc::new(std::sync::Mutex::new(None));
    let show_mascot = Arc::new(std::sync::atomic::AtomicBool::new(
        initial_state.show_mascot,
    ));
    let max_concurrent_subagents = Arc::new(std::sync::atomic::AtomicUsize::new(
        initial_state.max_concurrent_subagents,
    ));
    let active_run_cancel: Arc<Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>> =
        Arc::new(Mutex::new(None));

    let initial_cmd_tx = cmd_tx.clone();
    {
        let utx = ev_tx.clone();
        tokio::spawn(async move {
            if let Some(latest) =
                kraut_core::background_check_if_due(env!("CARGO_PKG_VERSION")).await
            {
                let _ = utx.send(TuiEvent::SetStatus(Some(format!(
                    "Update available: {latest} — run `kraut update`"
                ))));
            }
        });
    }
    if let Some(artifact_path) = watch_artifact {
        let wtx = ev_tx.clone();
        let wcmd = cmd_tx.clone();
        tokio::spawn(async move {
            let mut last_mtime = std::fs::metadata(&artifact_path)
                .and_then(|m| m.modified())
                .ok();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let cur = std::fs::metadata(&artifact_path)
                    .and_then(|m| m.modified())
                    .ok();
                if cur != last_mtime {
                    last_mtime = cur;
                    let _ = wtx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Artifact updated: {}",
                        artifact_path.display()
                    ))));
                    if !watch_artifact_no_autoreact {
                        let _ = wcmd.send(TuiCommand::SubmitPrompt(format!(
                            "The watched artifact '{}' was just updated. Please inspect the change briefly.",
                            artifact_path.display()
                        )));
                    }
                }
            }
        });
    }
    let session_for_exit = Arc::clone(&session);
    let perms_for_exit = Arc::clone(&permissions);
    let mut pending_initial_prompt: Option<String> = None;
    let backend = tokio::spawn(async move {
        if let Some(p) = initial_prompt
            && !p.trim().is_empty()
            && !show_trust_dialog
        {
            if show_sandbox_config {
                pending_initial_prompt = Some(p);
            } else {
                let _ = initial_cmd_tx.send(TuiCommand::SubmitPrompt(p));
            }
        }

        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                TuiCommand::TrustConfirmed => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let _ = trust_store.trust(&cwd);
                }
                TuiCommand::TrustDeclined | TuiCommand::Quit => {
                    if let Some(handle) = active_turn.lock().await.take() {
                        handle.abort();
                    }
                    break;
                }
                TuiCommand::QuitStopBackground => {
                    if let Some(handle) = active_turn.lock().await.take() {
                        handle.abort();
                    }
                    let mgr = BgManager::new();
                    for rec in mgr.list() {
                        if rec.status == kraut_core::BgStatus::Running {
                            let _ = mgr.stop(&rec.id);
                        }
                    }
                    break;
                }
                TuiCommand::InterruptTurn => {
                    let mut interrupted = false;
                    if let Some(cancel) = active_run_cancel.lock().await.take() {
                        cancel.store(true, std::sync::atomic::Ordering::Release);
                        interrupted = true;
                    }
                    if let Some(handle) = active_turn.lock().await.take() {
                        handle.abort();
                        interrupted = true;
                    }
                    if interrupted {
                        let _ = ev_tx.send(TuiEvent::SetBusy(false));
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            "Interrupted.".into(),
                        )));
                    }
                }
                TuiCommand::PermissionDecision { id, choice } => {
                    if let Some(tx) = pending_perms.lock().await.remove(&id) {
                        let resp = match choice {
                            PermissionChoice::AllowOnce => PermissionResponse::AllowOnce,
                            PermissionChoice::AllowSession => PermissionResponse::AllowAlways,
                            PermissionChoice::Deny => PermissionResponse::Deny,
                        };
                        let _ = tx.send(resp);
                    }
                }
                TuiCommand::SelectModel { provider, model } => {
                    let mut c = cfg.lock().await;
                    c.provider_id = provider.clone();
                    c.model = model.clone();
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "model": format!("{provider}:{model}")
                    }));
                    let display = provider_display_name(&registry, &provider);
                    let _ = ev_tx.send(TuiEvent::SetModel {
                        display_name: model.clone(),
                        provider: display,
                    });
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Model set to {provider}:{model} (saved)"
                    ))));
                }
                TuiCommand::SelectEffort(e) => {
                    let eff = from_effort_view(e);
                    cfg.lock().await.effort = eff;
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "effortLevel": eff.to_string()
                    }));
                    let _ = ev_tx.send(TuiEvent::SetEffort(e));
                }
                TuiCommand::SetPermissionMode(m) => {
                    let pm = from_mode_view(m);
                    permissions.lock().await.set_mode(pm);
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "permissions": { "defaultMode": pm.to_string() }
                    }));
                    let _ = ev_tx.send(TuiEvent::SetMode(m));
                }
                TuiCommand::SelectTheme(t) => {
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "theme": t.as_str()
                    }));
                    let _ = ev_tx.send(TuiEvent::SetTheme(t));
                }
                TuiCommand::SaveApiKey { provider, key } => {
                    let target = kraut_config::detect_provider_from_key(&key)
                        .map(str::to_string)
                        .unwrap_or_else(|| provider.clone());
                    let masked = kraut_config::mask_key(&key);
                    match kraut_config::set_api_key(&target, &key) {
                        Ok(()) => {
                            let mut switched_note = String::new();
                            let mut c = cfg.lock().await;
                            if c.provider_id != target {
                                c.provider_id = target.clone();
                                if let Some(def_model) = registry.default_model_for(&target) {
                                    c.model = def_model;
                                }
                                let _ = kraut_config::save_user_patch(&serde_json::json!({
                                    "model": format!("{}:{}", c.provider_id, c.model)
                                }));
                                let display = provider_display_name(&registry, &target);
                                let _ = ev_tx.send(TuiEvent::SetModel {
                                    display_name: c.model.clone(),
                                    provider: display,
                                });
                                switched_note =
                                    format!(" (auto-switched to '{target}:{}')", c.model);
                            }
                            let shadowing: Vec<String> =
                                kraut_config::discover_loose_keys(&settings)
                                    .into_iter()
                                    .filter(|d| {
                                        d.expected_provider == target && !d.is_plaintext_file
                                    })
                                    .map(|d| d.source)
                                    .collect();
                            let mut note = format!(
                                "Saved {masked} for '{target}' in OS keyring{switched_note}. Re-send your prompt to retry."
                            );
                            if !shadowing.is_empty() {
                                note.push_str(&format!(
                                    " Note: {} currently overrides the keyring — unset it to use the new key.",
                                    shadowing.join(", ")
                                ));
                            }
                            let _ =
                                ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(note)));
                        }
                        Err(e) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("Failed to store API key for '{target}': {e}"),
                            )));
                        }
                    }
                }
                TuiCommand::SelectSearchProvider(mode) => {
                    kraut_core::tools::set_search_provider(&mode);
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "search": { "provider": mode }
                    }));
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Web search provider set to '{mode}' (saved to ~/.kraut/settings.json)."
                    ))));
                }
                TuiCommand::ArchiveSessions(ids) => {
                    let id_set: std::collections::HashSet<&str> =
                        ids.iter().map(String::as_str).collect();
                    let mut chosen: Vec<_> = kraut_core::scan_all_sessions()
                        .into_iter()
                        .filter(|s| id_set.contains(s.id.as_str()))
                        .collect();
                    // Always archive oldest first.
                    chosen.sort_by_key(|s| (s.modified, s.id.clone()));
                    if chosen.is_empty() {
                        let _ = ev_tx.send(TuiEvent::SetArchiveStatus {
                            message: "Selected sessions were not found on disk.".into(),
                        });
                    } else {
                        let total = chosen.len();
                        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                        let dest_zip = kraut_core::default_archive_dir()
                            .join(format!("kraut-archive-{stamp}.zip"));
                        let _ = ev_tx.send(TuiEvent::SetArchiveProgress {
                            done: 0,
                            total,
                            message: format!(
                                "Archiving {total} session(s) oldest-first -> {} (local copies kept)",
                                dest_zip.display()
                            ),
                        });
                        match kraut_core::archive_sessions_with_report(&chosen, &dest_zip, true) {
                            Ok(rep) => {
                                let msg = format!(
                                    "Archived {} session(s) (oldest first): {} -> {} ({} img extracted, {} deduped) at {} (local kept)",
                                    rep.sessions_archived,
                                    kraut_core::format_bytes(rep.raw_bytes),
                                    kraut_core::format_bytes(rep.zip_bytes),
                                    rep.unique_images_extracted,
                                    rep.duplicate_images_deduped,
                                    rep.zip_path.display(),
                                );
                                let _ = ev_tx.send(TuiEvent::SetArchiveProgress {
                                    done: total,
                                    total,
                                    message: msg.clone(),
                                });
                                let _ =
                                    ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(msg)));
                            }
                            Err(e) => {
                                let msg = format!("Archive failed (local kept): {e}");
                                let _ = ev_tx.send(TuiEvent::SetArchiveStatus {
                                    message: msg.clone(),
                                });
                                let _ =
                                    ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(msg)));
                            }
                        }
                    }
                }
                TuiCommand::KevOptInDecision { download, remember } => {
                    if download {
                        if remember {
                            let _ = kraut_config::save_user_patch(&serde_json::json!({
                                "autoRouter": { "kevOptIn": "enabled" }
                            }));
                        }
                        let tx = ev_tx.clone();
                        let _ = tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            "Downloading Kev-0.6B (q4, 383 MB, pinned SHA-256) in background…"
                                .into(),
                        )));
                        tokio::spawn(async move {
                            match kraut_core::download_kev_q4_to_runtime().await {
                                Ok(dir) => {
                                    let _ = tx.send(TuiEvent::AppendEntry(
                                        TranscriptEntry::System(format!(
                                            "Kev-0.6B weights ready at {} (verified size).",
                                            dir.display()
                                        )),
                                    ));
                                }
                                Err(e) => {
                                    let _ = tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                        format!("Kev-0.6B background download failed: {e}"),
                                    )));
                                }
                            }
                        });
                    } else if remember {
                        let _ = kraut_config::save_user_patch(&serde_json::json!({
                            "autoRouter": { "kevOptIn": "declined" }
                        }));
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            "Kev-0.6B skipped (saved). Using heuristic + .jsonl retro routing. Run /kev anytime to opt in."
                                .into(),
                        )));
                    }
                }
                TuiCommand::ConfigChanged(ui) => {
                    let mut c = cfg.lock().await;
                    c.fast_mode = ui.fast_mode;
                    c.output_style = match ui.output_style {
                        tui_v2::OutputStyle::Default => OutputStyle::Default,
                        tui_v2::OutputStyle::Concise => OutputStyle::Concise,
                        tui_v2::OutputStyle::Explanatory => OutputStyle::Explanatory,
                        tui_v2::OutputStyle::Learning => OutputStyle::Learning,
                    };
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "theme": ui.theme.as_str(),
                        "fastMode": ui.fast_mode,
                        "outputStyle": c.output_style.to_string(),
                    }));
                }
                TuiCommand::ConfirmSandboxPolicy(policy) => {
                    let sb_mode = policy.mode;
                    kraut_core::set_active_policy(policy.clone());
                    kraut_core::set_sandbox_mode(sb_mode);
                    persist_sandbox_policy(&policy);
                    let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(policy.clone()));
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Sandbox policy active: mode={}, overlay={}, net_read={}, net_write={}, wasix={}, secrets={}, cache={}",
                        sb_mode.as_str(),
                        if policy.overlay_cwd { "on" } else { "off" },
                        policy.network_read.summary(),
                        policy.network_write.summary(),
                        if policy.prefer_wasix { "on" } else { "off" },
                        policy.secrets_label(),
                        policy.cache_label()
                    ))));
                    let _ = ev_tx.send(TuiEvent::SetPendingAccessNeeds(
                        kraut_core::pending_access_needs_count(),
                    ));
                    if let Some(p) = pending_initial_prompt.take() {
                        let _ = initial_cmd_tx.send(TuiCommand::SubmitPrompt(p));
                    }
                }
                TuiCommand::UpdateSandboxPolicy { policy, persist } => {
                    let sb_mode = policy.mode;
                    kraut_core::set_active_policy(policy.clone());
                    kraut_core::set_sandbox_mode(sb_mode);
                    if persist {
                        persist_sandbox_policy(&policy);
                    }
                    let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(policy.clone()));
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Sandbox policy updated{}: mode={}, overlay={}, net_read={}, net_write={}, wasix={}, secrets={}, cache={}",
                        if persist { " (saved)" } else { "" },
                        sb_mode.as_str(),
                        if policy.overlay_cwd { "on" } else { "off" },
                        policy.network_read.summary(),
                        policy.network_write.summary(),
                        if policy.prefer_wasix { "on" } else { "off" },
                        policy.secrets_label(),
                        policy.cache_label()
                    ))));
                    let _ = ev_tx.send(TuiEvent::SetPendingAccessNeeds(
                        kraut_core::pending_access_needs_count(),
                    ));
                }
                TuiCommand::ResolveAccessNeed { id, allow, persist } => {
                    if let Some(resolved) = kraut_core::resolve_access_need(id, allow, false) {
                        if allow && persist {
                            let cwd = cfg.lock().await.cwd.clone();
                            let updated = kraut_core::update_active_policy(&cwd, |p| {
                                p.allow_need(resolved.kind, &resolved.target);
                            });
                            persist_sandbox_policy(&updated);
                            let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(updated));
                        }
                        let verb = if allow { "allowed" } else { "denied" };
                        let _ =
                            ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                                "Sandbox need {verb}: {} {}",
                                resolved.kind.label(),
                                resolved.target
                            ))));
                    }
                    let _ = ev_tx.send(TuiEvent::SetPendingAccessNeeds(
                        kraut_core::pending_access_needs_count(),
                    ));
                }
                TuiCommand::ConfirmRunNetwork { target, network } => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let policy = kraut_core::effective_policy(&cwd);
                    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                    spawn_azci_run(
                        target,
                        network,
                        cwd,
                        policy,
                        Some(cancel),
                        Arc::clone(&last_overlay_files),
                        ev_tx.clone(),
                    );
                }
                TuiCommand::OpenSandboxPermissions => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let stores = kraut_core::discover_secrets_stores();
                    let _ = ev_tx.send(TuiEvent::SetDetectedSecretsStores(stores));
                    send_access_needs_sync(&ev_tx, &cwd, &last_overlay_files, false);
                }
                TuiCommand::AzciActionChoice {
                    kind,
                    index,
                    url,
                    retry_target,
                    is_ci,
                    network,
                } => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let policy = kraut_core::effective_policy(&cwd);
                    match (kind, index) {
                        (kraut_core::AzciActionKind::PaymentRequired, 0) => {
                            let target_url =
                                url.unwrap_or_else(|| "https://azlin.io/billing".to_string());
                            match open_url_safely(&target_url) {
                                Ok(opened) => {
                                    let _ =
                                        ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                            format!("Opened billing URL: {opened}"),
                                        )));
                                }
                                Err(err) => {
                                    let _ = ev_tx.send(TuiEvent::AppendEntry(
                                        TranscriptEntry::System(format!(
                                            "Could not launch browser ({err}). Open this billing URL:\n{target_url}"
                                        )),
                                    ));
                                }
                            }
                        }
                        (kraut_core::AzciActionKind::PaymentRequired, 1) => {
                            send_search_payments_modal(&ev_tx);
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                "Configure search/x402 budget in /search.".to_string(),
                            )));
                        }
                        (kraut_core::AzciActionKind::NoRunners, 0) => {
                            if !is_ci && !retry_target.trim().is_empty() {
                                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                                *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                                spawn_local_sandbox_run(
                                    retry_target,
                                    cwd,
                                    policy,
                                    Some(cancel),
                                    Arc::clone(&last_overlay),
                                    Arc::clone(&last_overlay_files),
                                    ev_tx.clone(),
                                );
                            } else if !retry_target.trim().is_empty() {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!(
                                        "Cannot execute CI event '{retry_target}' directly as a local shell command. Run `/run <cmd>` to execute locally in the sandbox."
                                    ),
                                )));
                            } else {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    "Run `/run <cmd>` to execute locally or re-run `/ci <subcommand>` to retry."
                                        .to_string(),
                                )));
                            }
                        }
                        (kraut_core::AzciActionKind::NoRunners, 1) => {
                            if retry_target.trim().is_empty() {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    "Configure a network via `/ci network create <name>` or `/run ci`, then re-run your `/ci` command."
                                        .to_string(),
                                )));
                                continue;
                            }
                            let mut probe_policy = policy.clone();
                            probe_policy.azci_network = None;
                            let mut options = match kraut_core::azci_bridge::detect_azci_network(
                                &cwd,
                                &probe_policy,
                            ) {
                                kraut_core::azci_bridge::AzciNetworkChoice::NeedsChoice(opts) => {
                                    opts
                                }
                                kraut_core::azci_bridge::AzciNetworkChoice::Configured(net) => {
                                    vec!["local (here)".to_string(), net]
                                }
                            };
                            if let Some(cur) = policy
                                .azci_network
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                && !options.iter().any(|o| o == cur)
                            {
                                options.push(cur.to_string());
                            }
                            let _ = ev_tx.send(TuiEvent::OpenRunNetworkModal {
                                target: retry_target,
                                options,
                            });
                        }
                        (kraut_core::AzciActionKind::VaultRequired, 0) => {
                            let needs = kraut_core::list_access_needs();
                            let overlay_files = last_overlay_files
                                .lock()
                                .ok()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            let stores = kraut_core::discover_secrets_stores();
                            let _ = ev_tx.send(TuiEvent::OpenSandboxModal {
                                policy,
                                needs,
                                overlay_files,
                                tab: tui_v2::SandboxModalTab::Policy,
                                selected: tui_v2::view_model::SANDBOX_ROW_SECRETS_STORE,
                                secrets_stores: stores,
                            });
                        }
                        (kraut_core::AzciActionKind::VaultRequired, 1) => {
                            let mut retry_policy = policy.clone();
                            retry_policy.secrets_store = None;
                            if is_ci {
                                let net = network
                                    .or_else(|| policy.azci_network.clone())
                                    .unwrap_or_else(|| "local (here)".to_string());
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    "[run] retrying CI without secrets store configured (note: workflows requiring vault secrets still need /sandbox)".to_string(),
                                )));
                                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                                *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                                spawn_azci_run(
                                    retry_target,
                                    net,
                                    cwd,
                                    retry_policy,
                                    Some(cancel),
                                    Arc::clone(&last_overlay_files),
                                    ev_tx.clone(),
                                );
                            } else if !retry_target.trim().is_empty() {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    "[run] retrying locally without secrets store".to_string(),
                                )));
                                let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                                *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                                spawn_local_sandbox_run(
                                    retry_target,
                                    cwd,
                                    retry_policy,
                                    Some(cancel),
                                    Arc::clone(&last_overlay),
                                    Arc::clone(&last_overlay_files),
                                    ev_tx.clone(),
                                );
                            }
                        }
                        _ => {}
                    }
                }
                TuiCommand::ResumeSession(id) => {
                    if let Some(snap) = kraut_core::FrozenManager::new().find(&id) {
                        {
                            let mut c = cfg.lock().await;
                            c.cwd = snap.cwd.clone();
                            if let Some(ref p) = snap.provider_id {
                                c.provider_id = p.clone();
                            }
                            if let Some(ref m) = snap.model {
                                c.model = m.clone();
                            }
                            if let Some(e) = snap.effort {
                                c.effort = e;
                            }
                            let display = provider_display_name(&registry, &c.provider_id);
                            let _ = ev_tx.send(TuiEvent::SetModel {
                                display_name: c.model.clone(),
                                provider: display,
                            });
                            let _ = ev_tx.send(TuiEvent::SetEffort(to_effort_view(c.effort)));
                        }
                        let store = Arc::new(SessionStore::new(
                            &snap.cwd,
                            Some(snap.session_id.clone()),
                            true,
                        ));
                        let loaded = if snap.messages.is_empty() {
                            store.load_messages()
                        } else {
                            snap.messages.clone()
                        };
                        *session.lock().await = store;
                        *checkpoints.lock().await = {
                            let mut cp = CheckpointManager::new(&snap.session_id);
                            let _ = cp.load();
                            cp
                        };
                        *messages.lock().await = loaded.clone();
                        let _ = ev_tx.send(TuiEvent::ClearTranscript);
                        for m in loaded {
                            let txt = m.text();
                            if !txt.trim().is_empty() {
                                let entry = match m.role {
                                    Role::User => TranscriptEntry::User(txt),
                                    Role::Assistant => TranscriptEntry::Assistant(txt),
                                };
                                let _ = ev_tx.send(TuiEvent::AppendEntry(entry));
                            }
                        }
                        let _ = ev_tx.send(TuiEvent::SetSessionId(snap.session_id.clone()));
                        let _ = kraut_core::FrozenManager::new().remove(&snap.id);
                        let _ =
                            ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                                "Resumed frozen snapshot {} (session {})",
                                snap.id, snap.session_id
                            ))));
                    } else {
                        let cwd = cfg.lock().await.cwd.clone();
                        let store = Arc::new(SessionStore::new(&cwd, Some(id.clone()), true));
                        let loaded = store.load_messages();
                        *session.lock().await = store;
                        *checkpoints.lock().await = {
                            let mut cp = CheckpointManager::new(&id);
                            let _ = cp.load();
                            cp
                        };
                        *messages.lock().await = loaded.clone();
                        let _ = ev_tx.send(TuiEvent::ClearTranscript);
                        for m in loaded {
                            let txt = m.text();
                            if !txt.trim().is_empty() {
                                let entry = match m.role {
                                    Role::User => TranscriptEntry::User(txt),
                                    Role::Assistant => TranscriptEntry::Assistant(txt),
                                };
                                let _ = ev_tx.send(TuiEvent::AppendEntry(entry));
                            }
                        }
                        let _ = ev_tx.send(TuiEvent::SetSessionId(id.clone()));
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Resumed session {id}"),
                        )));
                    }
                }
                TuiCommand::RewindCheckpoint(id) => match checkpoints.lock().await.rewind_to(&id) {
                    Ok(files) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Rewound {} file(s) to checkpoint {id}.", files.len()),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Rewind failed: {e}"
                        ))));
                    }
                },
                TuiCommand::SubmitBtw(question) => {
                    let _ = ev_tx.send(TuiEvent::SetBtwResponse {
                        answer: Some(String::new()),
                        streaming: true,
                    });
                    let reg = Arc::clone(&registry);
                    let c = cfg.lock().await.clone();
                    let tx = ev_tx.clone();
                    tokio::spawn(async move {
                        let Ok(provider) = reg.build_provider(&c.provider_id, c.betas.clone())
                        else {
                            let _ = tx.send(TuiEvent::SetBtwResponse {
                                answer: Some(format!(
                                    "Provider '{}' not configured.",
                                    c.provider_id
                                )),
                                streaming: false,
                            });
                            return;
                        };
                        let msgs = vec![Message::user_text(question)];
                        let req = kraut_core::StreamRequest {
                            model: &c.model,
                            system: "Answer concisely as a quick side-note without tool calls.",
                            messages: &msgs,
                            tools: &[],
                            effort: EffortLevel::Low,
                            thinking_mode: ThinkingMode::Disabled,
                            thinking_display: None,
                            thinking_budget_override: None,
                            max_tokens: Some(1024),
                            task_budget: None,
                            betas: &c.betas,
                            fast_mode: true,
                            cache_ttl: None,
                        };
                        let dtx = tx.clone();
                        match provider
                            .stream_message(&req, move |d| {
                                if let kraut_core::StreamDelta::Text(t) = d {
                                    let _ = dtx.send(TuiEvent::AppendBtwDelta(t));
                                }
                            })
                            .await
                        {
                            Ok(_) => {
                                let _ = tx.send(TuiEvent::SetBtwResponse {
                                    answer: None,
                                    streaming: false,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(TuiEvent::SetBtwResponse {
                                    answer: Some(format!("Error: {e}")),
                                    streaming: false,
                                });
                            }
                        }
                    });
                }
                TuiCommand::BranchBtw {
                    question,
                    answer,
                    switch,
                } => {
                    let cur = session.lock().await.clone();
                    let model = cfg.lock().await.model.clone();
                    let mut branched_msgs = messages.lock().await.clone();
                    branched_msgs.push(Message::user_text(question));
                    branched_msgs.push(Message {
                        role: Role::Assistant,
                        content: vec![kraut_core::ContentBlock::Text { text: answer }],
                    });
                    match cur.fork_into(None, Some(&model), &branched_msgs) {
                        Ok(forked) => {
                            let new_id = forked.session_id.clone();
                            let cur_mode = permissions.lock().await.mode();
                            if switch {
                                *session.lock().await = Arc::new(forked);
                                *checkpoints.lock().await = {
                                    let mut cp = CheckpointManager::new(&new_id);
                                    let _ = cp.load();
                                    cp
                                };
                                *messages.lock().await = branched_msgs.clone();
                                let _ = ev_tx.send(TuiEvent::ClearTranscript);
                                for m in branched_msgs {
                                    let txt = m.text();
                                    if !txt.trim().is_empty() {
                                        let entry = match m.role {
                                            Role::User => TranscriptEntry::User(txt),
                                            Role::Assistant => TranscriptEntry::Assistant(txt),
                                        };
                                        let _ = ev_tx.send(TuiEvent::AppendEntry(entry));
                                    }
                                }
                                let _ = ev_tx.send(TuiEvent::SetSessionId(new_id.clone()));
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!("Branched /btw and switched to session {new_id}."),
                                )));
                            } else {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!(
                                        "Forked /btw into background session {new_id}.\nResume with: {}",
                                        format_resume_command(&new_id, cur_mode)
                                    ),
                                )));
                            }
                        }
                        Err(e) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("Failed to branch /btw: {e}"),
                            )));
                        }
                    }
                }
                TuiCommand::SubmitSlash { command, args } => {
                    handle_tui_slash(
                        &command,
                        &args,
                        &registry,
                        &settings,
                        &loaded_paths,
                        strict_mcp,
                        &mcp_configs,
                        &mcp_runtime,
                        &loaded_plugins,
                        &cfg,
                        &messages,
                        &permissions,
                        &session,
                        &checkpoints,
                        &active_turn,
                        &active_run_cancel,
                        &usage_total,
                        &last_overlay,
                        &last_overlay_files,
                        &show_mascot,
                        &initial_cmd_tx,
                        &ev_tx,
                    )
                    .await;
                }
                TuiCommand::SubmitPrompt(prompt) => {
                    let _ =
                        ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::User(prompt.clone())));
                    let mut c = cfg.lock().await.clone();
                    if let Some(ref pool) = c.auto_pool {
                        let decision =
                            kraut_core::auto_router::select_from_pool_async(pool, &prompt).await;
                        let (pid, mid) = registry.resolve_spec(&decision.chosen_spec);
                        c.provider_id = pid.clone();
                        c.model = mid.clone();
                        c.effort = decision.effort;
                        c.auto_pool = None; // Avoid double-routing inside agent.rs
                        let display = provider_display_name(&registry, &pid);
                        let _ = ev_tx.send(TuiEvent::SetModel {
                            display_name: mid.clone(),
                            provider: display,
                        });
                        let _ = ev_tx.send(TuiEvent::SetEffort(to_effort_view(decision.effort)));
                        let _ =
                            ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                                "auto-router: {} -> {pid}:{mid} · effort={} ({})",
                                decision.complexity, decision.effort, decision.reason
                            ))));
                    }
                    let provider = match registry.build_provider(&c.provider_id, c.betas.clone()) {
                        Ok(p) => p,
                        Err(e) => {
                            let msg = e.to_string();
                            send_api_error_modal(&ev_tx, &c.provider_id, &msg, None, &settings);
                            let _ = ev_tx.send(TuiEvent::SetBusy(false));
                            continue;
                        }
                    };
                    *turn_count.lock().await += 1;
                    let _ = ev_tx.send(TuiEvent::SetBusy(true));

                    let msgs_arc = Arc::clone(&messages);
                    let perms_arc = Arc::clone(&permissions);
                    let sess_arc = session.lock().await.clone();
                    let mcp_clone = Arc::clone(&mcp_runtime);
                    let cp_arc = Arc::clone(&checkpoints);
                    let pending_arc = Arc::clone(&pending_perms);
                    let usage_arc = Arc::clone(&usage_total);
                    let tc_arc = Arc::clone(&turn_count);
                    let overlay_for_bridge = Arc::clone(&last_overlay_files);
                    let tx = ev_tx.clone();
                    let settings_clone = settings.clone();
                    let saw_agent_error = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let rate_limit_err: Arc<std::sync::Mutex<Option<String>>> =
                        Arc::new(std::sync::Mutex::new(None));
                    let turn_started = std::time::Instant::now();

                    let handle = tokio::spawn(async move {
                        let (agent_tx, mut agent_rx) = mpsc::unbounded_channel::<AgentEvent>();
                        let ui_tx = tx.clone();
                        let model_for_cost = c.model.clone();
                        let provider_for_err = c.provider_id.clone();
                        let settings_for_err = settings_clone.clone();
                        let cwd_for_bridge = c.cwd.clone();
                        let u_arc = Arc::clone(&usage_arc);
                        let t_arc = Arc::clone(&tc_arc);
                        let saw_err_bridge = Arc::clone(&saw_agent_error);
                        let rl_err_bridge = Arc::clone(&rate_limit_err);
                        let bridge = tokio::spawn(async move {
                            while let Some(ev) = agent_rx.recv().await {
                                match ev {
                                    AgentEvent::TextDelta { text } => {
                                        let _ = ui_tx.send(TuiEvent::StreamTextDelta(text));
                                    }
                                    AgentEvent::ThinkingDelta { text } => {
                                        let _ = ui_tx.send(TuiEvent::StreamThinkingDelta(text));
                                    }
                                    AgentEvent::ToolStarted { name, input, .. } => {
                                        let summary =
                                            kraut_core::tools::summarize_tool_call(&name, &input);
                                        let _ = ui_tx.send(TuiEvent::AppendEntry(
                                            TranscriptEntry::Tool {
                                                name,
                                                summary,
                                                output: None,
                                                status: ToolRunStatus::Running,
                                                diff: Vec::new(),
                                            },
                                        ));
                                    }
                                    AgentEvent::ToolFinished {
                                        output,
                                        is_error,
                                        diff,
                                        ..
                                    } => {
                                        let diff_lines = diff
                                            .as_deref()
                                            .map(DiffLine::parse_unified)
                                            .unwrap_or_default();
                                        let _ = ui_tx.send(TuiEvent::UpdateLastTool {
                                            output: Some(output),
                                            status: if is_error {
                                                ToolRunStatus::Error
                                            } else {
                                                ToolRunStatus::Done
                                            },
                                            diff: diff_lines,
                                        });
                                        send_access_needs_sync(
                                            &ui_tx,
                                            &cwd_for_bridge,
                                            &overlay_for_bridge,
                                            true,
                                        );
                                    }
                                    AgentEvent::UsageUpdated { usage, cost_usd: _ } => {
                                        let mut total = u_arc.lock().await;
                                        total.add(&usage);
                                        let turns = *t_arc.lock().await;
                                        let cost = total.estimated_cost_usd(&model_for_cost);
                                        let _ = ui_tx.send(TuiEvent::SetUsage(UsageStats {
                                            input_tokens: total.input_tokens,
                                            output_tokens: total.output_tokens,
                                            cache_read_tokens: total.cache_read_input_tokens,
                                            cache_write_tokens: total.cache_creation_input_tokens,
                                            cost_usd: cost,
                                            turn_count: turns,
                                            context_limit: 200_000,
                                            context_used: total.input_tokens + total.output_tokens,
                                        }));
                                    }
                                    AgentEvent::Info { message } => {
                                        let _ = ui_tx.send(TuiEvent::AppendEntry(
                                            TranscriptEntry::System(message),
                                        ));
                                    }
                                    AgentEvent::Error { message } => {
                                        saw_err_bridge
                                            .store(true, std::sync::atomic::Ordering::SeqCst);
                                        if kraut_core::is_rate_limit_error(&message) {
                                            if let Ok(mut g) = rl_err_bridge.lock() {
                                                *g = Some(message);
                                            }
                                        } else {
                                            send_api_error_modal(
                                                &ui_tx,
                                                &provider_for_err,
                                                &message,
                                                None,
                                                &settings_for_err,
                                            );
                                        }
                                    }
                                    AgentEvent::TurnComplete { .. } => {
                                        kraut_config::mark_key_healthy(&provider_for_err);
                                        send_access_needs_sync(
                                            &ui_tx,
                                            &cwd_for_bridge,
                                            &overlay_for_bridge,
                                            true,
                                        );
                                        let _ = ui_tx.send(TuiEvent::SetBusy(false));
                                    }
                                    _ => {}
                                }
                            }
                        });

                        let p_arc = Arc::clone(&pending_arc);
                        let p_ui = tx.clone();
                        let ask = move |req: PermissionRequest| {
                            let (rtx, rrx) = oneshot::channel();
                            let id = req.tool_use_id.clone();
                            let p_arc_inner = Arc::clone(&p_arc);
                            let p_ui_inner = p_ui.clone();
                            tokio::spawn(async move {
                                p_arc_inner.lock().await.insert(id.clone(), rtx);
                                let _ = p_ui_inner.send(TuiEvent::OpenPermissionPrompt(
                                    PermissionPromptState {
                                        id,
                                        tool_name: req.tool_name,
                                        summary: req.summary,
                                        diff: Vec::new(),
                                        selected: 0,
                                    },
                                ));
                            });
                            rrx
                        };

                        let mut msgs = msgs_arc.lock().await;
                        let mut perms = perms_arc.lock().await;
                        let mut cp = cp_arc.lock().await;
                        let turn_res = run_agent_turn(
                            &provider,
                            &c,
                            &mut msgs,
                            &mut perms,
                            &sess_arc,
                            Some(&mcp_clone),
                            Some(&mut *cp),
                            prompt,
                            agent_tx,
                            Some(ask),
                        )
                        .await;
                        let _ = bridge.await;

                        if let Err(e) = &turn_res {
                            let msg = e.to_string();
                            if !saw_agent_error.load(std::sync::atomic::Ordering::SeqCst) {
                                if kraut_core::is_rate_limit_error(&msg) {
                                    if let Ok(mut g) = rate_limit_err.lock() {
                                        *g = Some(msg);
                                    }
                                } else {
                                    send_api_error_modal(
                                        &tx,
                                        &c.provider_id,
                                        &msg,
                                        None,
                                        &settings_clone,
                                    );
                                }
                            }
                        }

                        if let Some(rl_msg) = rate_limit_err.lock().ok().and_then(|mut g| g.take())
                        {
                            let reset = kraut_core::extract_rate_limit_reset(&rl_msg);
                            let short_uid: String = uuid::Uuid::new_v4()
                                .simple()
                                .to_string()
                                .chars()
                                .take(10)
                                .collect();
                            let snap = kraut_core::FrozenSnapshot {
                                id: format!("frz-{short_uid}"),
                                label: Some(format!("paused: {}", c.model)),
                                cwd: c.cwd.clone(),
                                session_id: sess_arc.session_id.clone(),
                                parent_session_id: None,
                                provider_id: Some(c.provider_id.clone()),
                                model: Some(c.model.clone()),
                                effort: Some(c.effort),
                                messages: msgs.clone(),
                                pending_prompt: None,
                                bg_id: None,
                                worktree: None,
                                overlay_root: None,
                                pause_reason: Some("rate_limit".to_string()),
                                reset_at: reset.clone(),
                                elapsed_secs: Some(turn_started.elapsed().as_secs()),
                                status: Some("paused".to_string()),
                                frozen_at: chrono::Utc::now(),
                            };
                            let _ = kraut_core::FrozenManager::new().save(&snap);
                            let _ = tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                tui_v2::format_paused_rate_limit_line(&c.model, reset.as_deref()),
                            )));
                            let _ = tx
                                .send(TuiEvent::SetBackgroundItems(build_background_items(&c.cwd)));
                            let _ = tx.send(TuiEvent::SetBusy(false));
                        } else if turn_res.is_err() {
                            let _ = tx.send(TuiEvent::SetBusy(false));
                        }
                    });
                    *active_turn.lock().await = Some(handle);
                }
                TuiCommand::OpenBackgroundManager => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let items = build_background_items(&cwd);
                    let limit = max_concurrent_subagents.load(std::sync::atomic::Ordering::Relaxed);
                    let _ = ev_tx.send(TuiEvent::OpenBackgroundModal {
                        items,
                        max_concurrent: limit,
                    });
                }
                TuiCommand::BackgroundPause(id) => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let mgr = BgManager::new();
                    if mgr.find(&id).is_some() {
                        match mgr.pause(&id, "manual") {
                            Ok(rec) => {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!("Paused background agent {} (status=paused).", rec.id),
                                )));
                            }
                            Err(e) => {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                    format!("Failed to pause '{id}': {e}"),
                                )));
                            }
                        }
                    } else if kraut_core::FrozenManager::new().find(&id).is_some() {
                        let _ = ev_tx.send(TuiEvent::SetStatus(Some(format!(
                            "Snapshot '{id}' is already paused/frozen."
                        ))));
                    }
                    let items = build_background_items(&cwd);
                    let limit = max_concurrent_subagents.load(std::sync::atomic::Ordering::Relaxed);
                    let _ = ev_tx.send(TuiEvent::OpenBackgroundModal {
                        items,
                        max_concurrent: limit,
                    });
                }
                TuiCommand::BackgroundStop(id) => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let bg_mgr = BgManager::new();
                    if bg_mgr.find(&id).is_some() {
                        let _ = bg_mgr.stop(&id);
                    } else {
                        let _ = kraut_core::FrozenManager::new().remove(&id);
                    }
                    let items = build_background_items(&cwd);
                    let limit = max_concurrent_subagents.load(std::sync::atomic::Ordering::Relaxed);
                    let _ = ev_tx.send(TuiEvent::OpenBackgroundModal {
                        items,
                        max_concurrent: limit,
                    });
                }
                TuiCommand::BackgroundResume(id) => {
                    let bg_mgr = BgManager::new();
                    let target_id = if let Some(rec) = bg_mgr.find(&id) {
                        if rec.status == kraut_core::BgStatus::Paused {
                            match bg_mgr.resume(&id) {
                                Ok(_) => {
                                    let _ =
                                        ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                            format!("Resumed paused background process '{id}'."),
                                        )));
                                }
                                Err(e) => {
                                    let _ =
                                        ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                            format!("Failed to resume '{id}': {e}"),
                                        )));
                                }
                            }
                        }
                        rec.session_id
                    } else {
                        id
                    };
                    let _ = initial_cmd_tx.send(TuiCommand::ResumeSession(target_id));
                }
                TuiCommand::BackgroundCycleModel { id, model, effort } => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let bg_mgr = BgManager::new();
                    if bg_mgr.find(&id).is_some() {
                        let _ = bg_mgr.set_model_effort(
                            &id,
                            model,
                            effort.map(|e| e.as_str().to_string()),
                        );
                    } else {
                        let _ = kraut_core::FrozenManager::new().tune_model_effort(
                            &id,
                            None,
                            model,
                            effort.map(from_effort_view),
                        );
                    }
                    let _ = ev_tx.send(TuiEvent::SetBackgroundItems(build_background_items(&cwd)));
                }
                TuiCommand::SetMaxConcurrentSubagents(n) => {
                    let clamped = n.clamp(1, 64);
                    max_concurrent_subagents.store(clamped, std::sync::atomic::Ordering::Relaxed);
                    kraut_core::set_max_concurrent_subagents(clamped);
                    let _ = kraut_config::save_user_patch(&serde_json::json!({
                        "maxConcurrentSubagents": clamped
                    }));
                    let _ = ev_tx.send(TuiEvent::SetMaxConcurrentSubagents(clamped));
                }
                TuiCommand::PasteClipboardImage => match arboard::Clipboard::new() {
                    Ok(mut cb) => {
                        if let Ok(img) = cb.get_image() {
                            let width = img.width;
                            let height = img.height;
                            match save_clipboard_image_png(width, height, img.bytes.into_owned()) {
                                Ok(out_path) => {
                                    let _ = ev_tx.send(TuiEvent::InsertPromptText(format!(
                                        "@{} ",
                                        out_path.display()
                                    )));
                                    let _ = ev_tx.send(TuiEvent::SetStatus(Some(format!(
                                        "Attached clipboard image ({width}x{}): {}",
                                        height,
                                        out_path.display()
                                    ))));
                                }
                                Err(msg) => {
                                    let _ = ev_tx.send(TuiEvent::SetStatus(Some(msg)));
                                }
                            }
                        } else if let Ok(text) = cb.get_text()
                            && !text.is_empty()
                        {
                            let _ = ev_tx.send(TuiEvent::InsertPromptText(text));
                        }
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::SetStatus(Some(format!(
                            "Clipboard unavailable: {e}"
                        ))));
                    }
                },
            }
        }
    });

    let exit = tui_v2::run_tui_v2(initial_state, cmd_tx, ev_rx).await?;
    backend.abort();
    if matches!(exit, TuiExit::TrustDeclined) {
        println!("Exited without trusting folder.");
    } else {
        let cur_session = session_for_exit.lock().await.clone();
        if cur_session.has_persisted_data() {
            let cur_mode = perms_for_exit.lock().await.mode();
            let resume_cmd = format_resume_command(&cur_session.session_id, cur_mode);
            if let Some(title) = cur_session.title() {
                println!("Resume this session ({title}) with:\n{resume_cmd}");
            } else {
                println!("Resume this session with:\n{resume_cmd}");
            }
        }
    }
    Ok(())
}

fn save_clipboard_image_png(
    width: usize,
    height: usize,
    bytes: Vec<u8>,
) -> Result<PathBuf, String> {
    let w =
        u32::try_from(width).map_err(|_| format!("Clipboard image width out of range: {width}"))?;
    let h = u32::try_from(height)
        .map_err(|_| format!("Clipboard image height out of range: {height}"))?;
    if w == 0 || h == 0 {
        return Err("Clipboard image is empty (0x0)".to_string());
    }
    let rgba = image::RgbaImage::from_raw(w, h, bytes)
        .ok_or_else(|| format!("Clipboard image buffer mismatch for {w}x{h} RGBA data"))?;
    let tmp_dir = dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("tmp");
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Failed to create {}: {e}", tmp_dir.display()))?;
    let epoch_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let out_path = tmp_dir.join(format!("clipboard-{epoch_ms}.png"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&out_path)
            .map_err(|e| format!("Failed to create {}: {e}", out_path.display()))?;
    }
    if let Err(e) = rgba.save_with_format(&out_path, image::ImageFormat::Png) {
        let _ = std::fs::remove_file(&out_path);
        return Err(format!("Failed to save clipboard PNG: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&out_path);
            return Err(format!(
                "Failed to set permissions on {}: {e}",
                out_path.display()
            ));
        }
    }
    Ok(out_path)
}

fn persist_sandbox_policy(policy: &kraut_core::SandboxPolicy) {
    if let Ok(sb_val) = serde_json::to_value(policy.to_settings()) {
        let _ = kraut_config::save_user_patch(&serde_json::json!({ "sandbox": sb_val }));
    }
}

fn send_access_needs_sync(
    ev_tx: &mpsc::UnboundedSender<TuiEvent>,
    cwd: &Path,
    last_overlay_files: &Arc<std::sync::Mutex<Vec<String>>>,
    auto_prompt: bool,
) {
    let policy = kraut_core::effective_policy(cwd);
    let needs = kraut_core::list_access_needs();
    let overlay_files = last_overlay_files
        .lock()
        .ok()
        .map(|g| g.clone())
        .unwrap_or_default();
    let _ = ev_tx.send(TuiEvent::SyncAccessNeeds {
        policy,
        needs,
        overlay_files,
        auto_prompt,
    });
}

fn append_tail_bounded(buf: &mut String, line: &str, max_bytes: usize) {
    buf.push_str(line);
    buf.push('\n');
    if buf.len() > max_bytes {
        let mut drop_at = buf.len().saturating_sub(max_bytes);
        while drop_at < buf.len() && !buf.is_char_boundary(drop_at) {
            drop_at += 1;
        }
        buf.drain(..drop_at);
    }
}

fn open_url_safely(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("unsupported URL scheme".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid characters in URL".to_string());
    }
    #[cfg(target_os = "windows")]
    if trimmed
        .chars()
        .any(|c| matches!(c, '&' | '|' | '^' | '<' | '>' | '%' | '"'))
    {
        return Err("disallowed shell characters in URL".to_string());
    }

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(trimmed);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/c", "start", "", trimmed]);
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(trimmed);
        c
    };

    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(trimmed.to_string())
}

fn send_search_payments_modal(ev_tx: &mpsc::UnboundedSender<TuiEvent>) {
    let provider = kraut_core::tools::current_search_provider();
    let brave_key_status = std::env::var("BRAVE_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|k| format!("env ({})", kraut_config::mask_key(&k)))
        .or_else(|| {
            kraut_config::get_api_key("brave")
                .map(|k| format!("keyring ({})", kraut_config::mask_key(&k)))
        })
        .unwrap_or_else(|| "unset".into());
    let x402_enabled = provider == "brave-x402"
        || matches!(
            std::env::var("KRAUT_BRAVE_X402").ok().as_deref(),
            Some("1" | "true" | "yes" | "on")
        )
        || std::env::var("KRAUT_X402_PAYMENT_HEADER")
            .ok()
            .is_some_and(|s| !s.trim().is_empty());
    let cdp_url = std::env::var("KRAUT_CDP_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:9222".into());
    let rag_adapter_count = kraut_core::tools::current_search_settings()
        .rag_adapters
        .len();
    let selected = match provider.as_str() {
        "brave-x402" => 1,
        "cdp" => 2,
        "duckduckgo" => 3,
        "off" | "disabled" => 5,
        "layered" => 6,
        _ => 0,
    };
    let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::SearchPaymentsModal {
        provider,
        brave_key_status,
        x402_enabled,
        cdp_url,
        rag_adapter_count,
        selected,
    }));
}

fn spawn_azci_run(
    event: String,
    network: String,
    cwd: PathBuf,
    policy: kraut_core::SandboxPolicy,
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    last_overlay_files: Arc<std::sync::Mutex<Vec<String>>>,
    ev_tx: mpsc::UnboundedSender<TuiEvent>,
) {
    let args: Vec<String> = if network == "local (here)" {
        vec!["run".into(), "--node".into(), "here".into(), event.clone()]
    } else {
        vec!["run".into(), "-n".into(), network.clone(), event.clone()]
    };
    let label = format!("[run] azci {} (network: {network})", args.join(" "));
    spawn_azci_args(
        "run",
        args,
        label,
        event,
        true,
        Some(network),
        cwd,
        policy,
        cancel,
        last_overlay_files,
        ev_tx,
    );
}

#[allow(clippy::too_many_arguments)]
fn spawn_azci_args(
    tag: &'static str,
    args: Vec<String>,
    label: String,
    retry_target: String,
    is_ci: bool,
    network: Option<String>,
    cwd: PathBuf,
    policy: kraut_core::SandboxPolicy,
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    last_overlay_files: Arc<std::sync::Mutex<Vec<String>>>,
    ev_tx: mpsc::UnboundedSender<TuiEvent>,
) {
    const MAX_CAPTURED_BYTES: usize = 64 * 1024;
    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(label)));
    let _ = ev_tx.send(TuiEvent::SetBusy(true));
    std::thread::spawn(move || {
        let mut captured = String::new();
        let mut on_line = |line: &str| {
            append_tail_bounded(&mut captured, line, MAX_CAPTURED_BYTES);
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                line.to_string(),
            )));
        };
        let mut action_prompt = None;
        match kraut_core::azci_bridge::run_azci_via_self_streaming_with_policy(
            &args,
            &cwd,
            Some(&policy),
            cancel.as_ref(),
            &mut on_line,
        ) {
            Ok(outcome) => {
                if outcome.exit_code != 0 {
                    action_prompt = kraut_core::classify_azci_error(&captured, &policy);
                }
                let mut summary = format!(
                    "[{tag}] engine=azci · exit={} · detected_needs={}",
                    outcome.exit_code,
                    outcome.detected_needs.len()
                );
                if !outcome.detected_needs.is_empty() {
                    summary.push_str(" — open /sandbox to review");
                }
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(summary)));
            }
            Err(e) => {
                append_tail_bounded(&mut captured, &e, MAX_CAPTURED_BYTES);
                action_prompt = kraut_core::classify_azci_error(&captured, &policy);
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                    "[{tag}] azci failed: {e}"
                ))));
            }
        }
        let has_action = action_prompt.is_some();
        if let Some(prompt) = action_prompt {
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::AzciActionModal {
                kind: prompt.kind,
                message: prompt.message,
                url: prompt.url,
                options: prompt.options,
                selected: 0,
                retry_target,
                is_ci,
                network,
            }));
        }
        send_access_needs_sync(&ev_tx, &cwd, &last_overlay_files, !has_action);
        let _ = ev_tx.send(TuiEvent::SetBusy(false));
    });
}

/// Tokenize a shell-like argument string respecting single quotes, double quotes,
/// and POSIX backslash escapes without spawning a shell.
fn split_shell_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut token_started = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
        } else if in_double {
            match ch {
                '"' => in_double = false,
                '\\' => match chars.next() {
                    Some(next) if matches!(next, '"' | '\\' | '$' | '`' | '\n') => {
                        current.push(next);
                    }
                    Some(next) => {
                        current.push('\\');
                        current.push(next);
                    }
                    None => {
                        return Err(
                            "unterminated backslash escape inside double quotes".to_string()
                        );
                    }
                },
                other => current.push(other),
            }
        } else {
            match ch {
                c if c.is_whitespace() => {
                    if token_started {
                        args.push(std::mem::take(&mut current));
                        token_started = false;
                    }
                }
                '\'' => {
                    in_single = true;
                    token_started = true;
                }
                '"' => {
                    in_double = true;
                    token_started = true;
                }
                '\\' => match chars.next() {
                    Some(next) => {
                        current.push(next);
                        token_started = true;
                    }
                    None => {
                        return Err("trailing backslash escape in arguments".to_string());
                    }
                },
                other => {
                    current.push(other);
                    token_started = true;
                }
            }
        }
    }

    if in_single {
        return Err("unterminated single quote in arguments".to_string());
    }
    if in_double {
        return Err("unterminated double quote in arguments".to_string());
    }
    if token_started {
        args.push(current);
    }
    Ok(args)
}

#[allow(clippy::too_many_arguments)]
fn spawn_local_sandbox_run(
    cmd: String,
    cwd: PathBuf,
    policy: kraut_core::SandboxPolicy,
    cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    last_overlay: Arc<std::sync::Mutex<Option<kraut_core::OverlayPaths>>>,
    last_overlay_files: Arc<std::sync::Mutex<Vec<String>>>,
    ev_tx: mpsc::UnboundedSender<TuiEvent>,
) {
    const MAX_CAPTURED_BYTES: usize = 64 * 1024;
    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
        "[run] {cmd}"
    ))));
    let _ = ev_tx.send(TuiEvent::SetBusy(true));
    std::thread::spawn(move || {
        let mut captured = String::new();
        let mut on_line = |line: &str| {
            append_tail_bounded(&mut captured, line, MAX_CAPTURED_BYTES);
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                line.to_string(),
            )));
        };
        let mut action_prompt = None;
        match kraut_core::azci_bridge::run_local_sandboxed_streaming_cancelable(
            &cmd,
            &cwd,
            &policy,
            cancel.as_ref(),
            &mut on_line,
        ) {
            Ok(outcome) => {
                let engine_label = match &outcome.engine {
                    kraut_core::azci_bridge::RunEngine::Wasix => "WASIX".to_string(),
                    kraut_core::azci_bridge::RunEngine::OsSandbox(label) => {
                        format!("OS Sandbox ({label})")
                    }
                    kraut_core::azci_bridge::RunEngine::Azci { .. } => "azci".to_string(),
                };
                if let Some(ref ov) = outcome.overlay
                    && let Ok(mut slot) = last_overlay.lock()
                {
                    *slot = Some(ov.clone());
                }
                if !outcome.overlay_modified.is_empty()
                    && let Ok(mut files) = last_overlay_files.lock()
                {
                    *files = outcome
                        .overlay_modified
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect();
                }
                if outcome.exit_code != 0 {
                    action_prompt = kraut_core::classify_azci_error(&captured, &policy);
                }
                if let Some(note) = outcome.notice {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "[run] {note}"
                    ))));
                }
                let mut summary = format!(
                    "[run] engine={engine_label} · exit={} · overlay_modified={} · detected_needs={}",
                    outcome.exit_code,
                    outcome.overlay_modified.len(),
                    outcome.detected_needs.len()
                );
                if !outcome.detected_needs.is_empty() {
                    summary.push_str(" — open /sandbox to review");
                }
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(summary)));
            }
            Err(e) => {
                append_tail_bounded(&mut captured, &e, MAX_CAPTURED_BYTES);
                action_prompt = kraut_core::classify_azci_error(&captured, &policy);
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                    "[run] failed: {e}"
                ))));
            }
        }
        let has_action = action_prompt.is_some();
        if let Some(prompt) = action_prompt {
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::AzciActionModal {
                kind: prompt.kind,
                message: prompt.message,
                url: prompt.url,
                options: prompt.options,
                selected: 0,
                retry_target: cmd,
                is_ci: false,
                network: None,
            }));
        }
        send_access_needs_sync(&ev_tx, &cwd, &last_overlay_files, !has_action);
        let _ = ev_tx.send(TuiEvent::SetBusy(false));
    });
}

fn format_resume_command(session_id: &str, mode: PermissionMode) -> String {
    let mut parts = vec!["kraut".to_string()];
    match mode {
        PermissionMode::BypassPermissions => parts.push("--dangerously-skip-permissions".into()),
        PermissionMode::Manual => {}
        other => {
            parts.push("--permission-mode".into());
            parts.push(other.to_string());
        }
    }
    parts.push("--resume".into());
    parts.push(session_id.to_string());
    parts.join(" ")
}

#[allow(clippy::too_many_arguments)]
async fn handle_tui_slash(
    command: &str,
    args: &str,
    registry: &ProviderRegistry,
    settings: &Settings,
    loaded_paths: &[PathBuf],
    strict_mcp: bool,
    mcp_configs: &[String],
    mcp_runtime: &McpRuntime,
    loaded_plugins: &[kraut_core::LoadedPlugin],
    cfg: &Arc<Mutex<AgentConfig>>,
    messages: &Arc<Mutex<Vec<Message>>>,
    permissions: &Arc<Mutex<PermissionEngine>>,
    session: &Arc<Mutex<Arc<SessionStore>>>,
    checkpoints: &Arc<Mutex<CheckpointManager>>,
    active_turn: &Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
    active_run_cancel: &Arc<Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>>,
    usage_total: &Arc<Mutex<Usage>>,
    last_overlay: &Arc<std::sync::Mutex<Option<kraut_core::OverlayPaths>>>,
    last_overlay_files: &Arc<std::sync::Mutex<Vec<String>>>,
    show_mascot: &Arc<std::sync::atomic::AtomicBool>,
    cmd_tx: &mpsc::UnboundedSender<TuiCommand>,
    ev_tx: &mpsc::UnboundedSender<TuiEvent>,
) {
    let name = command.trim_start_matches('/').to_ascii_lowercase();
    match name.as_str() {
        "copy" => {
            let last = messages
                .lock()
                .await
                .iter()
                .rev()
                .find(|m| m.role == Role::Assistant)
                .map(Message::text)
                .unwrap_or_default();
            if last.trim().is_empty() {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "Nothing to copy yet.".into(),
                )));
            } else {
                match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(last.clone())) {
                    Ok(()) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            "Copied last assistant message to clipboard.".into(),
                        )));
                    }
                    Err(e) => {
                        let mut out = std::io::stdout();
                        if tui_v2::term_ext::write_osc52_clipboard(&mut out, &last).is_ok() {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                "Copied last assistant message via OSC 52 (terminal clipboard)."
                                    .into(),
                            )));
                        } else {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("Clipboard error: {e}"),
                            )));
                        }
                    }
                }
            }
        }
        "model" if !args.is_empty() => {
            let (pid, mid) = registry.resolve_spec(args);
            let mut c = cfg.lock().await;
            c.provider_id = pid.clone();
            c.model = mid.clone();
            let _ = kraut_config::save_user_patch(&serde_json::json!({
                "model": format!("{pid}:{mid}")
            }));
            let _ = ev_tx.send(TuiEvent::SetModel {
                display_name: mid.clone(),
                provider: provider_display_name(registry, &pid),
            });
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Model set to {pid}:{mid} (saved)"
            ))));
        }
        "effort" if !args.is_empty() => match args.parse::<EffortLevel>() {
            Ok(eff) => {
                cfg.lock().await.effort = eff;
                let _ = ev_tx.send(TuiEvent::SetEffort(to_effort_view(eff)));
            }
            Err(e) => {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(e)));
            }
        },
        "context" => {
            let c = cfg.lock().await.clone();
            let msgs = messages.lock().await.clone();
            let sys = build_system_prompt(&c);
            let ctx_bytes: usize = discover_context_files(&c.cwd, &c.add_dirs)
                .iter()
                .map(|(_, s)| s.len())
                .sum();
            let bd = compute_context_breakdown(&sys, ctx_bytes, &msgs, 200_000);
            let _ = ev_tx.send(TuiEvent::SetContextStats(vec![
                ContextStatItem {
                    label: "System Prompt".into(),
                    tokens: bd.system_prompt_tokens,
                    kind: ContextStatKind::System,
                },
                ContextStatItem {
                    label: "Context Files".into(),
                    tokens: bd.context_files_tokens,
                    kind: ContextStatKind::ContextFiles,
                },
                ContextStatItem {
                    label: "Messages".into(),
                    tokens: bd.user_message_tokens + bd.assistant_message_tokens,
                    kind: ContextStatKind::Messages,
                },
                ContextStatItem {
                    label: "Thinking".into(),
                    tokens: bd.thinking_tokens,
                    kind: ContextStatKind::Thinking,
                },
                ContextStatItem {
                    label: "Tools".into(),
                    tokens: bd.tool_tokens,
                    kind: ContextStatKind::Tools,
                },
                ContextStatItem {
                    label: "Free".into(),
                    tokens: bd.free_tokens,
                    kind: ContextStatKind::Free,
                },
            ]));
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::ContextModal { scroll: 0 }));
        }
        "compact" => {
            let mut msgs = messages.lock().await;
            let (compacted, removed) = compact_messages_summary(&msgs, 6);
            *msgs = compacted;
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Compacted conversation ({removed} older message(s) summarized)."
            ))));
        }
        "rewind" | "checkpoint" | "undo" => {
            let cp = checkpoints.lock().await;
            let items: Vec<CheckpointItem> = cp
                .list()
                .iter()
                .rev()
                .map(|t| CheckpointItem {
                    id: t.id.clone(),
                    turn_index: t.turn_index,
                    label: t.prompt_preview.clone(),
                    timestamp: t.timestamp.format("%H:%M:%S").to_string(),
                    files_changed: t
                        .snapshots
                        .iter()
                        .map(|s| s.path.display().to_string())
                        .collect(),
                    summary: format!("{} file(s)", t.snapshots.len()),
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::SetCheckpoints(items));
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::RewindPicker {
                selected: 0,
                scroll: 0,
            }));
        }
        "resume" | "continue" => {
            let cwd = cfg.lock().await.cwd.clone();
            let _ = ev_tx.send(TuiEvent::SetSessions(build_session_items(&cwd)));
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::ResumePicker {
                filter: String::new(),
                selected: 0,
                scroll: 0,
            }));
        }
        "diff" => {
            let cwd = cfg.lock().await.cwd.clone();
            let diff_out = tokio::process::Command::new("git")
                .arg("diff")
                .current_dir(&cwd)
                .output()
                .await
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            let lines = if diff_out.trim().is_empty() {
                vec![DiffLine {
                    kind: tui_v2::DiffLineKind::Context,
                    text: "Working tree has no unstaged git diff.".into(),
                }]
            } else {
                DiffLine::parse_unified(&diff_out)
            };
            let _ = ev_tx.send(TuiEvent::SetDiff {
                title: "git diff".into(),
                lines: lines.clone(),
            });
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::DiffModal {
                title: "git diff".into(),
                lines,
                scroll: 0,
            }));
        }
        "kev" | "auto-router" => {
            let status =
                if kraut_core::is_kev_downloaded() || kraut_core::find_kev_binary().is_some() {
                    Some("Kev-0.6B weights/binary already present locally.".to_string())
                } else {
                    None
                };
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::KevOptInModal {
                selected: 0,
                status,
            }));
        }
        "search" | "payments" | "web-search" => {
            send_search_payments_modal(ev_tx);
        }
        "archive" | "backup" => {
            let mut sessions = kraut_core::scan_all_sessions();
            // Always show oldest first so archiving drains the oldest chats first.
            sessions.sort_by_key(|s| (s.modified, s.id.clone()));
            let total: u64 = sessions.iter().map(|s| s.size_bytes).sum();
            let rows: Vec<ArchiveRow> = sessions
                .into_iter()
                .map(|s| {
                    let pct = s
                        .size_bytes
                        .saturating_mul(100)
                        .checked_div(total)
                        .unwrap_or(0)
                        .min(100) as u8;
                    ArchiveRow {
                        id: s.id,
                        source_label: s.source.slug().to_string(),
                        title: s.title,
                        modified_date: s.modified.format("%Y-%m-%d").to_string(),
                        size_bytes: s.size_bytes,
                        size_label: kraut_core::format_bytes(s.size_bytes),
                        pct_share: pct,
                        selected_for_archive: false,
                    }
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::ArchiveModal {
                rows,
                selected: 0,
                scroll: 0,
                date_from: String::new(),
                date_to: String::new(),
                editing_date: None,
                progress: None,
                status: None,
            }));
        }
        "providers" | "provider" => {
            let items: Vec<KeyValueItem> = registry
                .list_providers()
                .into_iter()
                .map(|p| {
                    let meta = kraut_config::provider_meta(&p.id);
                    let desc = kraut_config::builtin_provider(&p.id);
                    let custom = registry.providers_file().get(&p.id);
                    let auth = kraut_config::describe_auth_source(desc, custom, settings);
                    KeyValueItem::new(
                        format!(
                            "{} ({}:)",
                            p.display_name,
                            meta.aliases.first().copied().unwrap_or(&p.id)
                        ),
                        format!("{} · {}", meta.privacy, auth.as_deref().unwrap_or("unset")),
                    )
                    .with_status(if p.configured {
                        ItemStatus::Ok
                    } else {
                        ItemStatus::Inactive
                    })
                    .with_detail(format!("{} — {}", p.base_url, meta.notes))
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Providers".into(),
                subtitle: Some(
                    "Configure in ~/.kraut/providers.json or ~/.config/opencode/opencode.json"
                        .into(),
                ),
                items,
            });
        }
        "mcp" => {
            let mut items: Vec<KeyValueItem> = mcp_runtime
                .statuses()
                .iter()
                .map(|s| {
                    let val = if s.connected {
                        format!("connected · {} tool(s)", s.tool_count)
                    } else {
                        s.error.clone().unwrap_or_else(|| "disconnected".into())
                    };
                    KeyValueItem::new(s.name.clone(), val).with_status(if s.connected {
                        ItemStatus::Ok
                    } else {
                        ItemStatus::Error
                    })
                })
                .collect();
            if items.is_empty() {
                let cwd = cfg.lock().await.cwd.clone();
                let mcp = McpConfig::load(&cwd, strict_mcp, mcp_configs);
                for (k, v) in mcp.mcp_servers {
                    items.push(
                        KeyValueItem::new(k, format!("{v:?}")).with_status(ItemStatus::Inactive),
                    );
                }
            }
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "MCP Servers".into(),
                subtitle: Some("Live status via rmcp 3.17 SDK".into()),
                items,
            });
        }
        "plugin" | "plugins" | "marketplace" => {
            let items: Vec<KeyValueItem> = loaded_plugins
                .iter()
                .map(|p| {
                    KeyValueItem::new(
                        p.name.clone(),
                        format!("{} cmd(s), {} skill(s)", p.commands.len(), p.skills.len()),
                    )
                    .with_status(ItemStatus::Ok)
                    .with_detail(p.root.display().to_string())
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Plugins".into(),
                subtitle: Some("Loaded via --plugin-dir".into()),
                items,
            });
        }
        "agents" | "list-agents" | "peers" => {
            let mgr = BgManager::new();
            let items = mgr
                .list()
                .into_iter()
                .map(|r| {
                    KeyValueItem::new(
                        format!("{} ({})", r.id, r.name.as_deref().unwrap_or("-")),
                        format!("{} · pid {}", r.status, r.pid),
                    )
                    .with_status(if r.status == kraut_core::BgStatus::Running {
                        ItemStatus::Ok
                    } else {
                        ItemStatus::Inactive
                    })
                    .with_detail(r.prompt)
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Background Agents".into(),
                subtitle: Some("Managed via ~/.kraut/bg".into()),
                items,
            });
        }
        "memory" => {
            let c = cfg.lock().await.clone();
            let items = discover_context_files(&c.cwd, &c.add_dirs)
                .into_iter()
                .map(|(p, content)| {
                    KeyValueItem::new(p.display().to_string(), format!("{} bytes", content.len()))
                        .with_status(ItemStatus::Ok)
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Memory & Context Files".into(),
                subtitle: Some("CLAUDE.md, CLAUDE.local.md, KRAUT.md, AGENTS.md".into()),
                items,
            });
        }
        "hooks" => {
            let items = settings
                .hooks
                .iter()
                .map(|(event, matchers)| {
                    KeyValueItem::new(event.clone(), format!("{} matcher(s)", matchers.len()))
                        .with_status(ItemStatus::Ok)
                })
                .collect();
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Hooks".into(),
                subtitle: Some("Configured in settings.json".into()),
                items,
            });
        }
        "sandbox" => {
            let trimmed = args.trim();
            let cwd = cfg.lock().await.cwd.clone();
            if trimmed.is_empty() {
                let policy = kraut_core::effective_policy(&cwd);
                let needs = kraut_core::list_access_needs();
                let overlay_files = last_overlay_files
                    .lock()
                    .ok()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let _ = ev_tx.send(TuiEvent::OpenSandboxModal {
                    policy,
                    needs,
                    overlay_files,
                    tab: tui_v2::SandboxModalTab::Policy,
                    selected: 0,
                    secrets_stores: kraut_core::discover_secrets_stores(),
                });
            } else {
                let (sub, rest) = match trimmed.split_once(char::is_whitespace) {
                    Some((s, r)) => (s, r.trim()),
                    None => (trimmed, ""),
                };
                match sub.to_ascii_lowercase().as_str() {
                    "off" | "auto" | "strict" => match sub.parse::<kraut_core::SandboxMode>() {
                        Ok(m) => {
                            let updated = kraut_core::update_active_policy(&cwd, |p| p.mode = m);
                            kraut_core::set_sandbox_mode(m);
                            persist_sandbox_policy(&updated);
                            let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(updated));
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!("Sandbox mode set to '{}' (saved).", m.as_str()),
                            )));
                        }
                        Err(e) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(e)));
                        }
                    },
                    "needs" => {
                        let needs = kraut_core::list_access_needs();
                        let _ = ev_tx.send(TuiEvent::SetPendingAccessNeeds(
                            needs.iter().filter(|n| n.allowed.is_none()).count(),
                        ));
                        if needs.is_empty() {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                "No sandbox access needs recorded.".into(),
                            )));
                        } else {
                            let lines: Vec<String> = needs
                                .iter()
                                .map(|n| {
                                    let st = match n.allowed {
                                        None => "pending",
                                        Some(true) => "allowed",
                                        Some(false) => "denied",
                                    };
                                    format!(
                                        "  #{} [{}] {} {} (x{}, from {})",
                                        n.id,
                                        st,
                                        n.kind.label(),
                                        n.target,
                                        n.count,
                                        n.source
                                    )
                                })
                                .collect();
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!("Sandbox access needs:\n{}", lines.join("\n")),
                            )));
                        }
                    }
                    "allow-path" | "allow-write" | "allow-env" | "allow-read-host"
                    | "allow-write-host" => {
                        if rest.is_empty() {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("Usage: /sandbox {sub} <value>"),
                            )));
                        } else {
                            let kind = match sub.to_ascii_lowercase().as_str() {
                                "allow-path" => kraut_core::AccessNeedKind::PathRead,
                                "allow-write" => kraut_core::AccessNeedKind::PathWrite,
                                "allow-env" => kraut_core::AccessNeedKind::EnvVar,
                                "allow-read-host" => kraut_core::AccessNeedKind::NetRead,
                                _ => kraut_core::AccessNeedKind::NetWrite,
                            };
                            let updated = kraut_core::update_active_policy(&cwd, |p| {
                                p.allow_need(kind, rest);
                            });
                            persist_sandbox_policy(&updated);
                            let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(updated));
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!("Allowed {} '{}' (saved).", kind.label(), rest),
                            )));
                        }
                    }
                    "allow-port" => match rest.parse::<u16>() {
                        Ok(port) if port > 0 => {
                            let port_str = port.to_string();
                            let updated = kraut_core::update_active_policy(&cwd, |p| {
                                p.allow_need(kraut_core::AccessNeedKind::Port, &port_str);
                            });
                            persist_sandbox_policy(&updated);
                            let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(updated));
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!("Allowed port {port} (saved)."),
                            )));
                        }
                        _ => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                "Usage: /sandbox allow-port <1-65535>".into(),
                            )));
                        }
                    },
                    "overlay" => {
                        let parsed = match rest.to_ascii_lowercase().as_str() {
                            "on" | "true" | "1" => Some(true),
                            "off" | "false" | "0" => Some(false),
                            _ => None,
                        };
                        match parsed {
                            Some(enabled) => {
                                let updated = kraut_core::update_active_policy(&cwd, |p| {
                                    p.overlay_cwd = enabled;
                                });
                                persist_sandbox_policy(&updated);
                                let _ = ev_tx.send(TuiEvent::SetSandboxPolicy(updated));
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!(
                                        "Sandbox overlay CWD set to {} (saved).",
                                        if enabled { "on" } else { "off" }
                                    ),
                                )));
                            }
                            None => {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                    "Usage: /sandbox overlay on | off".into(),
                                )));
                            }
                        }
                    }
                    _ => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                            "Usage: /sandbox [off|auto|strict | needs | allow-path <p> | allow-write <p> | allow-env <VAR> | allow-read-host <h> | allow-write-host <h> | allow-port <port> | overlay on|off]".into(),
                        )));
                    }
                }
            }
        }
        "run" => {
            let cwd = cfg.lock().await.cwd.clone();
            let policy = kraut_core::effective_policy(&cwd);
            match kraut_core::azci_bridge::classify_run_target(args) {
                kraut_core::azci_bridge::RunTarget::Usage => {
                    let workflows = kraut_core::azci_bridge::discover_ci_workflows(&cwd);
                    let mut msg =
                        "Usage: /run <cmd> | /run ci | /run ci:push | /run <workflow.yml>"
                            .to_string();
                    if workflows.is_empty() {
                        msg.push_str("\nNo workflows found in .github/workflows/.");
                    } else {
                        msg.push_str("\nDiscovered workflows: ");
                        msg.push_str(&workflows.join(", "));
                    }
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(msg)));
                }
                kraut_core::azci_bridge::RunTarget::Ci { event, raw: _ } => {
                    match kraut_core::azci_bridge::detect_azci_network(&cwd, &policy) {
                        kraut_core::azci_bridge::AzciNetworkChoice::Configured(net) => {
                            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                            *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                            spawn_azci_run(
                                event,
                                net,
                                cwd,
                                policy,
                                Some(cancel),
                                Arc::clone(last_overlay_files),
                                ev_tx.clone(),
                            );
                        }
                        kraut_core::azci_bridge::AzciNetworkChoice::NeedsChoice(options) => {
                            let _ = ev_tx.send(TuiEvent::OpenRunNetworkModal {
                                target: event,
                                options,
                            });
                        }
                    }
                }
                kraut_core::azci_bridge::RunTarget::LocalSandbox { cmd } => {
                    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                    spawn_local_sandbox_run(
                        cmd,
                        cwd,
                        policy,
                        Some(cancel),
                        Arc::clone(last_overlay),
                        Arc::clone(last_overlay_files),
                        ev_tx.clone(),
                    );
                }
            }
        }
        "ci" => {
            let trimmed = args.trim();
            if trimmed.is_empty() {
                let help_msg = concat!(
                    "Usage: /ci <subcommand> [args...]  (built-in azci library; /ci help <cmd> for details)\n",
                    "Setup:     install (--ssh|--lan|claude), help, gui, --version\n",
                    "Run work:  run, status, wait, logs, artifacts, cancel, files, get, split\n",
                    "CI files:  check, job, plan, inventory, advise, context-pack, export, explain, report, stats, metrics\n",
                    "Machines:  network, join, leave, node (add|ls|update|discover|announce|requests|accept|refuse|ask), list, remove, uninstall, set, mesh, update, alert, forge\n",
                    "Agents:    mcp, skill, watch, watch-github, hooks\n",
                    "Storage:   cache, tool (tools), config, secret, credits, bench\n",
                    "Advanced:  trace, regress, workaround (workarounds), native, kvm\n",
                    "Tip: use `/run ci` or `/run <cmd>` for quick job runs with the network picker."
                );
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    help_msg.to_string(),
                )));
            } else {
                match split_shell_args(trimmed) {
                    Ok(parsed_args) if !parsed_args.is_empty() => {
                        let cwd = cfg.lock().await.cwd.clone();
                        let policy = kraut_core::effective_policy(&cwd);
                        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        *active_run_cancel.lock().await = Some(Arc::clone(&cancel));
                        spawn_azci_args(
                            "ci",
                            parsed_args,
                            format!("[ci] azci {trimmed}"),
                            String::new(),
                            false,
                            None,
                            cwd,
                            policy,
                            Some(cancel),
                            Arc::clone(last_overlay_files),
                            ev_tx.clone(),
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "/ci: {err}"
                        ))));
                    }
                }
            }
        }
        "mascot" => {
            let next = match args.trim().to_ascii_lowercase().as_str() {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                "" => !show_mascot.load(std::sync::atomic::Ordering::Relaxed),
                other => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Usage: /mascot [on|off] (got '{other}')"
                    ))));
                    return;
                }
            };
            show_mascot.store(next, std::sync::atomic::Ordering::Relaxed);
            let _ = kraut_config::save_user_patch(&serde_json::json!({
                "showMascot": next
            }));
            let _ = ev_tx.send(TuiEvent::SetShowMascot(next));
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Header mascot turned {} (saved).",
                if next { "on" } else { "off" }
            ))));
        }
        "login" => {
            let provider = cfg.lock().await.provider_id.clone();
            send_api_error_modal(
                ev_tx,
                &provider,
                "Paste a new API token to store in your OS keyring (auto-detects provider).",
                Some(tui_v2::ApiErrorKind::Auth),
                settings,
            );
        }
        "keys" => {
            let stored = kraut_config::list_all_key_meta();
            let loose = kraut_config::discover_loose_keys(settings);
            let mut items: Vec<KeyValueItem> = Vec::new();
            for k in stored {
                let role = if k.active { "active" } else { "standby" };
                let st = match k.status {
                    kraut_config::KeyStatus::Active => ItemStatus::Ok,
                    kraut_config::KeyStatus::Stale => ItemStatus::Warning,
                    kraut_config::KeyStatus::Invalid => ItemStatus::Error,
                };
                items.push(
                    KeyValueItem::new(
                        format!("keyring:{} [{}]", k.provider, k.label),
                        format!("{} · {} · {}", k.masked, role, k.status),
                    )
                    .with_status(st)
                    .with_detail(
                        k.last_error
                            .unwrap_or_else(|| "Stored securely in OS keyring.".into()),
                    ),
                );
            }
            for d in loose {
                let det = d
                    .detected_provider
                    .as_deref()
                    .unwrap_or(&d.expected_provider);
                let note = if d.mismatch {
                    format!(
                        "MISMATCH! looks like '{det}' key inside '{}'",
                        d.expected_provider
                    )
                } else if d.already_in_keyring {
                    "Already imported into OS keyring (safe to delete plaintext copy)".into()
                } else if d.is_plaintext_file {
                    format!(
                        "Plaintext file — run: kraut auth import --source {} --remove-file",
                        d.source
                    )
                } else {
                    format!(
                        "Loose env var — run: kraut auth import --source {}",
                        d.source
                    )
                };
                items.push(
                    KeyValueItem::new(d.source, format!("{} · detected={det}", d.masked))
                        .with_status(if d.mismatch || d.is_plaintext_file {
                            ItemStatus::Warning
                        } else {
                            ItemStatus::Inactive
                        })
                        .with_detail(note),
                );
            }
            if items.is_empty() {
                items.push(
                    KeyValueItem::new(
                        "No API keys stored",
                        "Run /login or `kraut auth login --key <TOKEN>`",
                    )
                    .with_status(ItemStatus::Inactive),
                );
            }
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "API Key Vault".into(),
                subtitle: Some(
                    "CLI: kraut auth scan | kraut auth import | kraut auth prune".into(),
                ),
                items,
            });
        }
        "rate-limit-options" => {
            let provider = cfg.lock().await.provider_id.clone();
            send_api_error_modal(
                ev_tx,
                &provider,
                "Switch model/provider, paste another key, or inspect usage/quotas.",
                Some(tui_v2::ApiErrorKind::RateLimit),
                settings,
            );
        }
        "usage" | "cost" | "stats" => {
            let log = kraut_core::UsageLog::new();
            let sum = log.summarize();
            let _ = ev_tx.send(TuiEvent::SetUsageSummary(sum));
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::UsageModal));
        }
        "about" | "ver" | "version" => {
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::AboutModal));
        }
        "doctor" | "checkup" => {
            let c = cfg.lock().await.clone();
            let mut items = vec![
                KeyValueItem::new("Version", format!("v{}", env!("CARGO_PKG_VERSION")))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Active Model", format!("{}/{}", c.provider_id, c.model))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Effort", c.effort.to_string()).with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Permission Mode",
                    permissions.lock().await.mode().to_string(),
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new("MCP Tools", mcp_runtime.tools().len().to_string())
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Plugins", loaded_plugins.len().to_string())
                    .with_status(ItemStatus::Ok),
            ];
            for p in loaded_paths {
                items.push(
                    KeyValueItem::new("Settings", p.display().to_string())
                        .with_status(ItemStatus::Ok),
                );
            }
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Doctor".into(),
                subtitle: Some("Environment & configuration health".into()),
                items,
            });
        }
        "clear" | "reset" | "new" => {
            messages.lock().await.clear();
            let _ = ev_tx.send(TuiEvent::ClearTranscript);
        }
        "rename" | "name" => {
            let cur = session.lock().await.clone();
            if args.trim().is_empty() {
                let current = cur.title().unwrap_or_else(|| "(untitled)".into());
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "Current session name: {current} — usage: /rename <new-name>"
                ))));
            } else {
                match cur.set_title(args.trim()) {
                    Ok(()) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Session renamed to '{}' ({}).", args.trim(), cur.session_id),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Failed to rename session: {e}"
                        ))));
                    }
                }
            }
        }
        "fork" | "branch" => {
            let cur = session.lock().await.clone();
            let msgs = messages.lock().await.clone();
            let model = cfg.lock().await.model.clone();
            match cur.fork_into(None, Some(&model), &msgs) {
                Ok(forked) => {
                    let new_id = forked.session_id.clone();
                    let cur_mode = permissions.lock().await.mode();
                    *session.lock().await = Arc::new(forked);
                    *checkpoints.lock().await = {
                        let mut cp = CheckpointManager::new(&new_id);
                        let _ = cp.load();
                        cp
                    };
                    let _ = ev_tx.send(TuiEvent::SetSessionId(new_id.clone()));
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Forked session into {new_id} ({} message(s)).\nResume with: {}",
                        msgs.len(),
                        format_resume_command(&new_id, cur_mode)
                    ))));
                }
                Err(e) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Failed to fork session: {e}"
                    ))));
                }
            }
        }
        "import" => {
            let trimmed = args.trim();
            match split_shell_args(trimmed) {
                Err(err) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "/import: {err}"
                    ))));
                }
                Ok(parsed) if parsed.is_empty() || parsed.len() > 2 => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                        "Usage: /import <host-path> [overlay-rel-dest]".to_string(),
                    )));
                }
                Ok(parsed) => {
                    let cwd = cfg.lock().await.cwd.clone();
                    let policy = kraut_core::effective_policy(&cwd);
                    let src_raw = PathBuf::from(&parsed[0]);
                    let host_src = if src_raw.is_absolute() {
                        src_raw
                    } else {
                        cwd.join(src_raw)
                    };
                    let rel_dst = parsed.get(1).map(PathBuf::from);
                    let existing_ov = last_overlay.lock().ok().and_then(|g| g.clone());
                    let overlay_res = if let Some(ov) = existing_ov {
                        Ok(ov)
                    } else if policy.overlay_cwd {
                        let ov_id = format!("run-{}", std::process::id());
                        match kraut_core::prepare_overlay(&ov_id, &cwd) {
                            Ok(ov) => {
                                if let Ok(mut slot) = last_overlay.lock() {
                                    *slot = Some(ov.clone());
                                }
                                Ok(ov)
                            }
                            Err(e) => Err(e),
                        }
                    } else {
                        Err("No active sandbox overlay and overlay_cwd is disabled (enable it in /sandbox).".to_string())
                    };
                    match overlay_res.and_then(|ov| {
                        let written =
                            kraut_core::overlay_import_path(&ov, &host_src, rel_dst.as_deref())?;
                        let modified = kraut_core::overlay_modified_files(&ov).unwrap_or_default();
                        if let Ok(mut files) = last_overlay_files.lock() {
                            *files = modified.iter().map(|p| p.display().to_string()).collect();
                        }
                        Ok(written)
                    }) {
                        Ok(written) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!(
                                    "Imported {} path(s) into sandbox overlay: {}",
                                    written.len(),
                                    written
                                        .iter()
                                        .take(8)
                                        .map(|p| p.display().to_string())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ),
                            )));
                        }
                        Err(e) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("/import failed: {e}"),
                            )));
                        }
                    }
                }
            }
        }
        "overview" => {
            let cwd = cfg.lock().await.cwd.clone();
            let policy = kraut_core::effective_policy(&cwd);
            let overlay_count = last_overlay_files.lock().ok().map(|g| g.len()).unwrap_or(0);
            let mascot_enabled = show_mascot.load(std::sync::atomic::Ordering::Relaxed);
            let tx = ev_tx.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let sessions = kraut_core::scan_all_sessions();
                let disk = kraut_core::compute_disk_overview(&sessions);
                let usage = kraut_core::UsageLog::new().summarize();
                let retro = kraut_core::analyze_retro_sessions(25);
                let bg = BgManager::new().list();
                let frozen = kraut_core::FrozenManager::new().list();
                let pending_access_needs = kraut_core::pending_access_needs_count();

                let mut sessions_by_source: Vec<(String, usize, String)> = disk
                    .by_source
                    .into_iter()
                    .map(|(src, (count, bytes))| (src, count, kraut_core::format_bytes(bytes)))
                    .collect();
                sessions_by_source.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

                let bg_agents = bg
                    .into_iter()
                    .take(10)
                    .map(|r| {
                        let id = r
                            .name
                            .clone()
                            .unwrap_or_else(|| r.id.chars().take(8).collect());
                        let detail = r
                            .model
                            .unwrap_or_else(|| r.prompt.chars().take(36).collect());
                        (id, r.status.to_string(), detail)
                    })
                    .collect();
                let frozen_snapshots = frozen
                    .into_iter()
                    .take(10)
                    .map(|s| {
                        let label = s.label.unwrap_or_else(|| "(unlabeled)".to_string());
                        (
                            s.id,
                            label,
                            s.messages.len(),
                            s.frozen_at.format("%Y-%m-%d %H:%M").to_string(),
                        )
                    })
                    .collect();

                let data = tui_v2::view_model::OverviewData {
                    total_sessions: disk.total_sessions,
                    total_disk_label: kraut_core::format_bytes(disk.total_bytes),
                    sessions_by_source,
                    today_spend: format!("${:.4}", usage.today_cost_usd),
                    week_spend: format!("${:.4}", usage.last_7d_cost_usd),
                    month_spend: format!("${:.4}", usage.this_month_cost_usd),
                    all_time_spend: format!("${:.4}", usage.total_cost_usd),
                    total_turns: usage.total_turns,
                    retro_sessions_scanned: retro.sessions_scanned,
                    retro_findings_count: retro.findings.len(),
                    retro_savings: format!("${:.4}", retro.total_savings_usd),
                    sandbox_mode: policy.mode.to_string(),
                    sandbox_overlay: if policy.overlay_cwd {
                        format!("on ({overlay_count} modified)")
                    } else {
                        "off".to_string()
                    },
                    sandbox_secrets: policy.secrets_store.unwrap_or_else(|| "off".to_string()),
                    sandbox_cache: policy.cache_url.unwrap_or_else(|| "off".to_string()),
                    pending_access_needs,
                    mascot_enabled,
                    bg_agents,
                    frozen_snapshots,
                };
                let _ = tx.send(TuiEvent::OpenModal(ActiveModal::OverviewModal {
                    data: Box::new(data),
                    scroll: 0,
                }));
            })
            .await;
        }
        "freeze" => {
            let trimmed = args.trim();
            let mgr = kraut_core::FrozenManager::new();
            if trimmed == "list" {
                let snaps = mgr.list();
                if snaps.is_empty() {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                        "No frozen snapshots saved.".to_string(),
                    )));
                } else {
                    let mut out = format!("Frozen snapshots ({}):", snaps.len());
                    for s in snaps {
                        let lbl = s.label.as_deref().unwrap_or("-");
                        let mdl = s.model.as_deref().unwrap_or("-");
                        out.push_str(&format!(
                            "\n  {} · label={lbl} · model={mdl} · msgs={} · {}",
                            s.id,
                            s.messages.len(),
                            s.frozen_at.format("%Y-%m-%d %H:%M")
                        ));
                    }
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(out)));
                }
            } else if let Some(id) = trimmed.strip_prefix("rm ").map(str::trim) {
                match mgr.remove(id) {
                    Ok(removed) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Removed frozen snapshot {}.", removed.id),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Failed to remove frozen snapshot: {e}"
                        ))));
                    }
                }
            } else if let Some(id) = trimmed.strip_prefix("resume ").map(str::trim) {
                let _ = cmd_tx.send(TuiCommand::ResumeSession(id.to_string()));
            } else {
                if let Some(handle) = active_turn.lock().await.take() {
                    handle.abort();
                    let _ = ev_tx.send(TuiEvent::SetBusy(false));
                }
                let bg_mgr = BgManager::new();
                let short_uid: String = uuid::Uuid::new_v4()
                    .simple()
                    .to_string()
                    .chars()
                    .take(10)
                    .collect();
                let snap_id = format!("frz-{short_uid}");
                let snapshot = if !trimmed.is_empty()
                    && let Some(bg_rec) = bg_mgr.find(trimmed)
                {
                    let _ = bg_mgr.stop(&bg_rec.id);
                    let bg_msgs =
                        SessionStore::new(&bg_rec.cwd, Some(bg_rec.session_id.clone()), false)
                            .load_messages();
                    kraut_core::FrozenSnapshot {
                        id: snap_id.clone(),
                        label: bg_rec.name.or_else(|| Some(trimmed.to_string())),
                        cwd: bg_rec.cwd,
                        session_id: bg_rec.session_id,
                        parent_session_id: None,
                        provider_id: None,
                        model: bg_rec.model,
                        effort: None,
                        messages: bg_msgs,
                        pending_prompt: None,
                        bg_id: Some(bg_rec.id),
                        worktree: bg_rec.worktree,
                        overlay_root: None,
                        pause_reason: None,
                        reset_at: None,
                        elapsed_secs: None,
                        status: Some("frozen".to_string()),
                        frozen_at: chrono::Utc::now(),
                    }
                } else {
                    let cur = session.lock().await.clone();
                    let c = cfg.lock().await.clone();
                    let msgs = messages.lock().await.clone();
                    let overlay_root = last_overlay.lock().ok().and_then(|g| {
                        g.as_ref().map(|ov| {
                            if ov.is_cow_clone {
                                ov.merged_dir.clone()
                            } else {
                                ov.upper_dir.clone()
                            }
                        })
                    });
                    kraut_core::FrozenSnapshot {
                        id: snap_id.clone(),
                        label: (!trimmed.is_empty()).then(|| trimmed.to_string()),
                        cwd: c.cwd,
                        session_id: cur.session_id.clone(),
                        parent_session_id: None,
                        provider_id: Some(c.provider_id),
                        model: Some(c.model),
                        effort: Some(c.effort),
                        messages: msgs,
                        pending_prompt: None,
                        bg_id: None,
                        worktree: None,
                        overlay_root,
                        pause_reason: None,
                        reset_at: None,
                        elapsed_secs: None,
                        status: Some("frozen".to_string()),
                        frozen_at: chrono::Utc::now(),
                    }
                };
                match mgr.save(&snapshot) {
                    Ok(_) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                            "Frozen snapshot saved as {} ({} message(s)). Resume with: /resume {}",
                            snapshot.id,
                            snapshot.messages.len(),
                            snapshot.id
                        ))));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Failed to freeze snapshot: {e}"
                        ))));
                    }
                }
            }
        }
        "export" => {
            let trimmed = args.trim();
            let parsed = match split_shell_args(trimmed) {
                Ok(p) => p,
                Err(err) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "/export: {err}"
                    ))));
                    return;
                }
            };
            let existing_ov = last_overlay.lock().ok().and_then(|g| g.clone());
            if parsed.len() == 1 && parsed[0] == "overlay" {
                match existing_ov {
                    Some(ov) => match kraut_core::overlay_apply(&ov) {
                        Ok(applied) => {
                            let modified =
                                kraut_core::overlay_modified_files(&ov).unwrap_or_default();
                            if let Ok(mut files) = last_overlay_files.lock() {
                                *files = modified.iter().map(|p| p.display().to_string()).collect();
                            }
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                format!(
                                    "Applied {} overlay file(s) to {}.",
                                    applied.len(),
                                    ov.original_cwd.display()
                                ),
                            )));
                        }
                        Err(e) => {
                            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                format!("/export overlay failed: {e}"),
                            )));
                        }
                    },
                    None => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                            "No active sandbox overlay to apply.".to_string(),
                        )));
                    }
                }
                return;
            }
            if parsed.len() == 2 {
                match existing_ov {
                    Some(ov) => {
                        let dst_raw = PathBuf::from(&parsed[1]);
                        let host_dst = if dst_raw.is_absolute() {
                            dst_raw
                        } else {
                            ov.original_cwd.join(dst_raw)
                        };
                        match kraut_core::overlay_export_path(&ov, Path::new(&parsed[0]), &host_dst)
                        {
                            Ok(written) => {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                                    format!(
                                        "Exported {} path(s) from overlay '{}' to {}.",
                                        written.len(),
                                        parsed[0],
                                        host_dst.display()
                                    ),
                                )));
                            }
                            Err(e) => {
                                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                                    format!("/export failed: {e}"),
                                )));
                            }
                        }
                    }
                    None => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                            "No active sandbox overlay for path export.".to_string(),
                        )));
                    }
                }
                return;
            }
            if parsed.len() == 1
                && let Some(ref ov) = existing_ov
                && !Path::new(&parsed[0]).is_absolute()
                && {
                    let ov_root = if ov.is_cow_clone {
                        &ov.merged_dir
                    } else {
                        &ov.upper_dir
                    };
                    ov_root.join(&parsed[0]).exists()
                }
            {
                let host_dst = ov.original_cwd.join(&parsed[0]);
                match kraut_core::overlay_export_path(ov, Path::new(&parsed[0]), &host_dst) {
                    Ok(written) => {
                        let _ =
                            ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                                "Exported {} overlay path(s) to {}.",
                                written.len(),
                                host_dst.display()
                            ))));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "/export failed: {e}"
                        ))));
                    }
                }
                return;
            }
            let cur = session.lock().await.clone();
            let msgs = messages.lock().await.clone();
            let short_id: String = cur.session_id.chars().take(8).collect();
            let dest = if parsed.is_empty() {
                cfg.lock()
                    .await
                    .cwd
                    .join(format!("kraut-session-{short_id}.md"))
            } else {
                let p = PathBuf::from(&parsed[0]);
                if p.is_absolute() {
                    p
                } else {
                    cfg.lock().await.cwd.join(p)
                }
            };
            match cur.export_markdown(&msgs, &dest) {
                Ok(bytes) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Exported {} message(s) ({bytes} bytes) to {}",
                        msgs.len(),
                        dest.display()
                    ))));
                }
                Err(e) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Failed to export session: {e}"
                    ))));
                }
            }
        }
        "recap" => {
            let cur = session.lock().await.clone();
            let c = cfg.lock().await.clone();
            let msg_count = messages.lock().await.len();
            let total = usage_total.lock().await.clone();
            let cost = total.estimated_cost_usd(&c.model);
            let cur_mode = permissions.lock().await.mode();
            let title = cur.title().unwrap_or_else(|| "(untitled)".into());
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Session Recap\n  ID:       {}\n  Title:    {title}\n  Model:    {}:{}\n  Effort:   {}\n  Messages: {msg_count}\n  Tokens:   in={} out={}\n  Cost:     ${cost:.4}\n  Resume:   {}",
                cur.session_id,
                c.provider_id,
                c.model,
                c.effort,
                total.input_tokens,
                total.output_tokens,
                format_resume_command(&cur.session_id, cur_mode)
            ))));
        }
        "cd" if !args.is_empty() => {
            let target = PathBuf::from(args);
            let resolved = if target.is_absolute() {
                target
            } else {
                cfg.lock().await.cwd.join(target)
            };
            if resolved.is_dir() {
                cfg.lock().await.cwd = resolved.clone();
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "Changed directory to {}",
                    resolved.display()
                ))));
            } else {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                    "Not a directory: {}",
                    resolved.display()
                ))));
            }
        }
        "add-dir" if !args.is_empty() => {
            let p = PathBuf::from(args);
            cfg.lock().await.add_dirs.push(p.clone());
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Added directory {}",
                p.display()
            ))));
        }
        "fast" => {
            let mut c = cfg.lock().await;
            c.fast_mode = !c.fast_mode;
            let enabled = c.fast_mode;
            drop(c);
            let _ = ev_tx.send(TuiEvent::SetFastMode(enabled));
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Fast mode {}",
                if enabled { "enabled" } else { "disabled" }
            ))));
        }
        "desktop" | "app" => {
            if cfg!(feature = "gui") {
                match std::env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .arg("gui")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                }) {
                    Ok(_) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            "Launched Kraut Code GUI (`kraut gui`).".into(),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Failed to launch GUI: {e}"
                        ))));
                    }
                }
            } else {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "This CLI build does not include the static Azul GUI. Install `kraut-with-gui-*` from https://krautcode.app or run `kraut update`."
                        .into(),
                )));
            }
        }
        "voice" => {
            let gui_status = if cfg!(feature = "gui") {
                (
                    "Azul Speech engine",
                    "available via static azul-dll (NativeFirst / Builtin Whisper)",
                    ItemStatus::Ok,
                )
            } else {
                (
                    "Azul Speech engine",
                    "install kraut-with-gui-* to enable built-in speech/dictation",
                    ItemStatus::Warning,
                )
            };
            let items = vec![
                KeyValueItem::new(gui_status.0, gui_status.1).with_status(gui_status.2),
                KeyValueItem::new(
                    "Backend",
                    "azul::unified::speech::{Speech, SpeechSession, SpeechPreference::NativeFirst}",
                )
                .with_status(ItemStatus::None),
                KeyValueItem::new(
                    "Platform recognizers",
                    "Apple Speech on macOS/iOS, Builtin Whisper fallback on Linux/Windows/Android",
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "GUI dictation",
                    "Live! Click `Dictate (Voice)` in `/desktop` (`kraut gui`) — runs Speech::listen_blocking on a background Azul Thread",
                )
                .with_status(ItemStatus::Ok),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Voice & Dictation".into(),
                subtitle: Some("Powered by Azul unified Speech API".into()),
                items,
            });
        }
        "remote-control" | "rc" | "mobile" | "ios" | "android" => {
            let state_path = kraut_core::companion_state_path();
            let offer = std::fs::read_to_string(&state_path)
                .ok()
                .and_then(|txt| kraut_core::PairingOffer::parse(&txt).ok())
                .or_else(|| {
                    let placeholder = uuid::Uuid::new_v4().simple().to_string();
                    let created = kraut_core::generate_pairing_offer(&placeholder).ok()?;
                    let _ = kraut_core::save_pairing_offer(&created, &state_path);
                    Some(created)
                });
            match offer {
                Some(offer) => {
                    let offer_text = offer.to_text();
                    let sas_code = kraut_core::format_code(kraut_core::confirmation_code(
                        &offer.secret,
                        &offer.ticket,
                        "pending-phone",
                    ));
                    let relay = kraut_core::RelaySpec::from_env();
                    let (qr_lines, status) = match kraut_core::QrCode::encode(offer_text.as_bytes())
                    {
                        Ok(qr) => (
                            kraut_core::render_qr_half_blocks(&qr),
                            format!(
                                "Relay: {} · Saved: {} · Run `kraut gui` for live iroh ticket.",
                                relay.label(),
                                state_path.display()
                            ),
                        ),
                        Err(e) => (
                            Vec::new(),
                            format!(
                                "Offer exceeds QR cap ({e}) · Relay: {} · paste azrv2 text.",
                                relay.label()
                            ),
                        ),
                    };
                    let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::QrPairingModal {
                        offer_text,
                        sas_code,
                        alpn: kraut_core::KRAUT_ALPN.to_string(),
                        qr_lines,
                        status,
                    }));
                }
                None => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(
                        "Failed to generate pairing offer from OS entropy.".into(),
                    )));
                }
            }
        }
        "plan" => {
            permissions.lock().await.set_mode(PermissionMode::Plan);
            let _ = ev_tx.send(TuiEvent::SetMode(PermissionModeView::Plan));
            if args.trim().is_empty() {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "Switched to Plan mode (read-only planning; press Shift+Tab to cycle).".into(),
                )));
            } else {
                let _ = cmd_tx.send(TuiCommand::SubmitPrompt(format!(
                    "Create a clear, minimal implementation plan before editing files:\n\n{}",
                    args.trim()
                )));
            }
        }
        "autocompact" => {
            if args.trim().is_empty() {
                let cur = cfg.lock().await.autocompact_tokens;
                let desc = cur
                    .map(|n| format!("{n} tokens"))
                    .unwrap_or_else(|| "disabled".into());
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "Autocompact: {desc} — usage: /autocompact <auto|off|tokens>=100000>"
                ))));
            } else {
                match parse_autocompact_window(args, 180_000) {
                    Ok(window) => {
                        cfg.lock().await.autocompact_tokens = window;
                        let desc = window
                            .map(|n| format!("{n} tokens"))
                            .unwrap_or_else(|| "disabled".into());
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Autocompact set to {desc}."),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(e)));
                    }
                }
            }
        }
        "focus" => {
            let _ = ev_tx.send(TuiEvent::SetFocusMode(true));
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                "Focus mode enabled (toggle off inside /config).".into(),
            )));
        }
        "tui" => {
            let enabled = !args.trim().eq_ignore_ascii_case("compact")
                && args.trim().eq_ignore_ascii_case("focus");
            let _ = ev_tx.send(TuiEvent::SetFocusMode(enabled));
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                "TUI layout updated. Use /config or /focus to toggle compact header density."
                    .into(),
            )));
        }
        "scroll-speed" => {
            if let Ok(speed) = args.trim().parse::<u16>() {
                let clamped = speed.clamp(1, 10);
                let _ = ev_tx.send(TuiEvent::SetScrollSpeed(clamped));
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "Scroll speed set to {clamped} line(s)/tick."
                ))));
            } else {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "Usage: /scroll-speed <1..10>".into(),
                )));
            }
        }
        "output-style" => {
            let mut c = cfg.lock().await;
            let next = match args.trim().to_ascii_lowercase().as_str() {
                "default" => OutputStyle::Default,
                "concise" => OutputStyle::Concise,
                "explanatory" => OutputStyle::Explanatory,
                "learning" => OutputStyle::Learning,
                "" => match c.output_style {
                    OutputStyle::Default => OutputStyle::Concise,
                    OutputStyle::Concise => OutputStyle::Explanatory,
                    OutputStyle::Explanatory => OutputStyle::Learning,
                    OutputStyle::Learning => OutputStyle::Default,
                },
                other => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Unknown output style '{other}' (expected: default, concise, explanatory, learning)"
                    ))));
                    return;
                }
            };
            c.output_style = next;
            drop(c);
            let view_style = match next {
                OutputStyle::Default => ViewOutputStyle::Default,
                OutputStyle::Concise => ViewOutputStyle::Concise,
                OutputStyle::Explanatory => ViewOutputStyle::Explanatory,
                OutputStyle::Learning => ViewOutputStyle::Learning,
            };
            let _ = ev_tx.send(TuiEvent::SetOutputStyle(view_style));
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Output style set to {next}."
            ))));
        }
        "statusline" => {
            let c = cfg.lock().await.clone();
            let items = vec![
                KeyValueItem::new("Model", format!("{}/{}", c.provider_id, c.model))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Effort", c.effort.to_string()).with_status(ItemStatus::Ok),
                KeyValueItem::new("Output Style", c.output_style.to_string())
                    .with_status(ItemStatus::None),
                KeyValueItem::new("Fast Mode", c.fast_mode.to_string())
                    .with_status(ItemStatus::None),
                KeyValueItem::new("Brief Mode", c.brief.to_string()).with_status(ItemStatus::None),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Status Line".into(),
                subtitle: Some("Customize via statusLine in settings.json".into()),
                items,
            });
        }
        "keybindings" => {
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::HelpModal {
                tab: HelpTab::Keybindings,
                scroll: 0,
            }));
        }
        "auto-mode-setup" => {
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::PermissionsModal {
                tab: 0,
                selected: 0,
                scroll: 0,
            }));
        }
        "setup-bedrock" | "setup-vertex" => {
            let is_bedrock = name == "setup-bedrock";
            let items = if is_bedrock {
                vec![
                    KeyValueItem::new("Provider prefix", "bedrock:<model-id>")
                        .with_status(ItemStatus::None),
                    KeyValueItem::new("Region env", "AWS_REGION / AWS_DEFAULT_REGION")
                        .with_status(ItemStatus::None),
                    KeyValueItem::new("Auth env", "AWS_ACCESS_KEY_ID / AWS_PROFILE")
                        .with_status(ItemStatus::None),
                    KeyValueItem::new("Inspect", "Run `kraut providers show bedrock`")
                        .with_status(ItemStatus::Ok),
                ]
            } else {
                vec![
                    KeyValueItem::new("Provider prefix", "vertex:<model-id>")
                        .with_status(ItemStatus::None),
                    KeyValueItem::new(
                        "Project env",
                        "CLOUD_ML_REGION / ANTHROPIC_VERTEX_PROJECT_ID",
                    )
                    .with_status(ItemStatus::None),
                    KeyValueItem::new("Auth", "Application Default Credentials (gcloud auth)")
                        .with_status(ItemStatus::None),
                    KeyValueItem::new("Inspect", "Run `kraut providers show vertex`")
                        .with_status(ItemStatus::Ok),
                ]
            };
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: if is_bedrock {
                    "Amazon Bedrock Setup".into()
                } else {
                    "Google Vertex Setup".into()
                },
                subtitle: Some("Use /model to switch once credentials are configured".into()),
                items,
            });
        }
        "status" => {
            let c = cfg.lock().await.clone();
            let cur = session.lock().await.clone();
            let total = usage_total.lock().await.clone();
            let cost = total.estimated_cost_usd(&c.model);
            let sha: String = kraut_core::program_sha384().chars().take(16).collect();
            let items = vec![
                KeyValueItem::new("Version", format!("v{}", env!("CARGO_PKG_VERSION")))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Binary SHA-384", format!("{sha}…")).with_status(ItemStatus::Ok),
                KeyValueItem::new("Session ID", cur.session_id.clone())
                    .with_status(ItemStatus::None),
                KeyValueItem::new("Model", format!("{}/{}", c.provider_id, c.model))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Effort", c.effort.to_string()).with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Permission Mode",
                    permissions.lock().await.mode().to_string(),
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new("Working Dir", c.cwd.display().to_string())
                    .with_status(ItemStatus::None),
                KeyValueItem::new(
                    "Session Cost",
                    format!(
                        "${cost:.4} ({} in / {} out)",
                        total.input_tokens, total.output_tokens
                    ),
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new("Keyring Keys", {
                    let mut provs: Vec<String> = kraut_config::list_all_key_meta()
                        .into_iter()
                        .map(|k| k.provider)
                        .collect();
                    provs.sort();
                    provs.dedup();
                    if provs.is_empty() {
                        "(none)".into()
                    } else {
                        provs.join(", ")
                    }
                })
                .with_status(ItemStatus::None),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Session Status".into(),
                subtitle: Some("Live runtime & integrity snapshot".into()),
                items,
            });
        }
        "logout" => {
            let target = args.trim();
            if target.is_empty() {
                let mut stored: Vec<String> = kraut_config::list_all_key_meta()
                    .into_iter()
                    .map(|k| k.provider)
                    .collect();
                stored.sort();
                stored.dedup();
                let msg = if stored.is_empty() {
                    "No API keys are currently stored in the OS keyring.".to_string()
                } else {
                    format!(
                        "Stored keyring providers: {} — usage: /logout <provider>",
                        stored.join(", ")
                    )
                };
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(msg)));
            } else {
                match kraut_config::delete_api_key(target) {
                    Ok(()) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                            format!("Removed '{target}' API key from the OS keyring."),
                        )));
                    }
                    Err(e) => {
                        let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                            "Failed to remove '{target}' key: {e}"
                        ))));
                    }
                }
            }
        }
        "skills" => {
            let cwd = cfg.lock().await.cwd.clone();
            let mut items: Vec<KeyValueItem> = all_commands()
                .iter()
                .filter(|c| c.action == kraut_core::SlashAction::RunSkillPrompt)
                .map(|c| {
                    KeyValueItem::new(format!("/{}", c.name), c.description)
                        .with_status(ItemStatus::Ok)
                })
                .collect();
            for s in kraut_core::discover_external_skills(&cwd) {
                items.push(
                    KeyValueItem::new(format!("/{} (ext)", s.name), s.description)
                        .with_status(ItemStatus::None),
                );
            }
            for p in loaded_plugins {
                for s in &p.skills {
                    items.push(
                        KeyValueItem::new(format!("/{}:{}", p.name, s.name), s.description.clone())
                            .with_status(ItemStatus::None),
                    );
                }
            }
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Skills".into(),
                subtitle: Some("Built-in + OMP/Pi + plugin SKILL.md commands".into()),
                items,
            });
        }
        "reload-plugins" | "reload-skills" => {
            let cwd = cfg.lock().await.cwd.clone();
            let mut dirs = Vec::new();
            let local_plugins = cwd.join(".claude").join("plugins");
            if local_plugins.is_dir() {
                dirs.push(local_plugins);
            }
            let (reloaded, warnings) = load_plugins(&dirs, strict_mcp);
            let count = reloaded
                .iter()
                .map(|p| p.skills.len() + p.commands.len())
                .sum::<usize>();
            let items = build_slash_items(&reloaded, &cwd);
            let _ = ev_tx.send(TuiEvent::SetSlashCommands(items));
            let suffix = if warnings.is_empty() {
                String::new()
            } else {
                format!(" ({} warning(s))", warnings.len())
            };
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Reloaded slash palette: {} plugin(s), {count} plugin skill/command item(s){suffix}.",
                reloaded.len()
            ))));
        }
        "tasks" | "bashes" => {
            let records = BgManager::new().list();
            let items: Vec<KeyValueItem> = if records.is_empty() {
                vec![
                    KeyValueItem::new(
                        "No background agents",
                        "Start one with `kraut --bg <prompt>`",
                    )
                    .with_status(ItemStatus::None),
                ]
            } else {
                records
                    .into_iter()
                    .map(|r| {
                        let label = r.name.unwrap_or_else(|| r.id.chars().take(8).collect());
                        let status = match r.status {
                            kraut_core::bg::BgStatus::Running => ItemStatus::Ok,
                            kraut_core::bg::BgStatus::Paused => ItemStatus::Warning,
                            kraut_core::bg::BgStatus::Stopped => ItemStatus::Warning,
                            kraut_core::bg::BgStatus::Exited => ItemStatus::None,
                        };
                        KeyValueItem::new(
                            label,
                            format!("pid={} · {} · {}", r.pid, r.session_id, r.prompt),
                        )
                        .with_status(status)
                    })
                    .collect()
            };
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Background Tasks".into(),
                subtitle: Some("Manage with `kraut agents` / `kraut logs` / `kraut stop`".into()),
                items,
            });
        }
        "workflows" => {
            let cwd = cfg.lock().await.cwd.clone();
            let wf_dir = cwd.join(".github").join("workflows");
            let mut items = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&wf_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e == "yml" || e == "yaml")
                    {
                        items.push(
                            KeyValueItem::new(
                                entry.file_name().to_string_lossy().to_string(),
                                p.display().to_string(),
                            )
                            .with_status(ItemStatus::Ok),
                        );
                    }
                }
            }
            if items.is_empty() {
                items.push(
                    KeyValueItem::new("No workflows found", "Looked in .github/workflows/")
                        .with_status(ItemStatus::None),
                );
            }
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Workflows".into(),
                subtitle: Some("Repository workflow definitions".into()),
                items,
            });
        }
        "changelog" | "release-notes" => {
            let items = vec![
                KeyValueItem::new(
                    format!("v{} (current)", env!("CARGO_PKG_VERSION")),
                    "PQC azlin-crypto signing, SHA-384 verification, /about pixel art, /help Docs tab, Claude JSON/stream-json parity",
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Releases",
                    "https://github.com/fschutt/kraut-code/releases",
                )
                .with_status(ItemStatus::None),
                KeyValueItem::new("Check updates", "Run `/upgrade` or `kraut update --check`")
                    .with_status(ItemStatus::None),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Changelog".into(),
                subtitle: Some("Kraut Code release highlights".into()),
                items,
            });
        }
        "insights" => {
            let summary = kraut_core::UsageLog::new().summarize();
            let top_provider = summary
                .by_provider
                .first()
                .map(|p| format!("{} (${:.4})", p.provider, p.cost_usd))
                .unwrap_or_else(|| "none".into());
            let top_model = summary
                .by_model
                .first()
                .map(|m| format!("{} (${:.4})", m.model, m.cost_usd))
                .unwrap_or_else(|| "none".into());
            let items = vec![
                KeyValueItem::new("Total turns", summary.total_turns.to_string())
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Sessions tracked", summary.unique_sessions.to_string())
                    .with_status(ItemStatus::None),
                KeyValueItem::new("Today spend", format!("${:.4}", summary.today_cost_usd))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("7d spend", format!("${:.4}", summary.last_7d_cost_usd))
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Month spend",
                    format!("${:.4}", summary.this_month_cost_usd),
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new("Top provider", top_provider).with_status(ItemStatus::None),
                KeyValueItem::new("Top model", top_model).with_status(ItemStatus::None),
                KeyValueItem::new(
                    "Retro analysis",
                    "Run `kraut usage --retro` for downgrade savings",
                )
                .with_status(ItemStatus::None),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Insights".into(),
                subtitle: Some("Local usage analytics from ~/.kraut/usage.jsonl".into()),
                items,
            });
        }
        "privacy-settings" => {
            let sb = kraut_core::sandbox_status();
            let items = vec![
                KeyValueItem::new("Telemetry", "Disabled (100% local CLI)")
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Key storage", "OS keyring / Keychain (never logged)")
                    .with_status(ItemStatus::Ok),
                KeyValueItem::new("Sandbox backend", sb.backend.label())
                    .with_status(ItemStatus::None),
                KeyValueItem::new("Sandbox mode", sb.mode.as_str()).with_status(ItemStatus::None),
                KeyValueItem::new(
                    "Session storage",
                    "Local JSONL (~/.kraut/sessions & ~/.claude/projects)",
                )
                .with_status(ItemStatus::None),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Privacy Settings".into(),
                subtitle: Some("Local-first security & data posture".into()),
                items,
            });
        }
        "terminal-setup" => {
            let term = std::env::var("TERM_PROGRAM")
                .or_else(|_| std::env::var("TERM"))
                .unwrap_or_else(|_| "unknown".into());
            let items = vec![
                KeyValueItem::new("Detected terminal", term).with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Text selection",
                    "Mouse capture is disabled by default so native click-drag select works",
                )
                .with_status(ItemStatus::Ok),
                KeyValueItem::new(
                    "Truecolor",
                    std::env::var("COLORTERM").unwrap_or_else(|_| "not set".into()),
                )
                .with_status(ItemStatus::None),
                KeyValueItem::new(
                    "Drag & drop",
                    "Supported (paths are automatically unescaped)",
                )
                .with_status(ItemStatus::Ok),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "Terminal Setup".into(),
                subtitle: Some("Selection, colors, and drag-and-drop diagnostics".into()),
                items,
            });
        }
        "chrome" => {
            let cdp_url =
                std::env::var("KRAUT_CDP_URL").unwrap_or_else(|_| "http://127.0.0.1:9222".into());
            let rag_adapter_count = kraut_core::tools::current_search_settings()
                .rag_adapters
                .len();
            let _ = ev_tx.send(TuiEvent::OpenModal(ActiveModal::SearchPaymentsModal {
                provider: kraut_core::tools::current_search_provider(),
                brave_key_status: "check /search".into(),
                x402_enabled: false,
                cdp_url,
                rag_adapter_count,
                selected: 2,
            }));
        }
        "ide" => {
            let items = vec![
                KeyValueItem::new(
                    "TERM_PROGRAM",
                    std::env::var("TERM_PROGRAM").unwrap_or_else(|_| "unset".into()),
                )
                .with_status(ItemStatus::None),
                KeyValueItem::new(
                    "VSCODE_IPC_HOOK",
                    if std::env::var_os("VSCODE_IPC_HOOK_CLI").is_some() {
                        "detected"
                    } else {
                        "not detected"
                    },
                )
                .with_status(ItemStatus::None),
                KeyValueItem::new("Desktop GUI", "Run `/desktop` (`kraut gui`) anytime")
                    .with_status(ItemStatus::Ok),
            ];
            let _ = ev_tx.send(TuiEvent::OpenInspector {
                title: "IDE Integration".into(),
                subtitle: Some("Detected editor environment".into()),
                items,
            });
        }
        "upgrade" => {
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                "Checking GitHub Releases for updates…".into(),
            )));
            match kraut_core::check_latest_release(
                kraut_core::UPDATE_DEFAULT_REPO,
                env!("CARGO_PKG_VERSION"),
                None,
            )
            .await
            {
                Ok(res) if !res.update_available => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Kraut Code is up to date (v{}).",
                        res.current_version
                    ))));
                }
                Ok(res) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Update available: v{} -> {}. Run `kraut update` to install & verify SHA-384.",
                        res.current_version, res.latest_version
                    ))));
                }
                Err(e) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Update check failed: {e}"
                    ))));
                }
            }
        }
        "debug" => {
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Debug filter: {} (restart with `--debug [filter]` or `--debug-file <path>` for full trace logs).",
                if args.trim().is_empty() {
                    "default"
                } else {
                    args.trim()
                }
            ))));
        }
        "goal" => {
            if args.trim().is_empty() {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "Usage: /goal <objective> — pins a goal prompt for the next turn.".into(),
                )));
            } else {
                let _ = cmd_tx.send(TuiCommand::SubmitPrompt(format!(
                    "Goal for this session — work steadily until complete and verified:\n\n{}",
                    args.trim()
                )));
            }
        }
        "loop" | "proactive" => {
            let mut c = cfg.lock().await;
            c.proactivity = match c.proactivity {
                ProactivityMode::Proactive => ProactivityMode::Default,
                _ => ProactivityMode::Proactive,
            };
            let next = c.proactivity;
            drop(c);
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Proactivity mode set to {next:?}."
            ))));
        }
        "subtask" | "background" | "bg" => {
            if args.trim().is_empty() {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(
                    "Usage: /background <prompt> (or launch detached via `kraut --bg <prompt>`)."
                        .into(),
                )));
            } else {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "Tip: run `kraut --bg \"{}\"` for a detached worktree agent; running inline now.",
                    args.trim()
                ))));
                let _ = cmd_tx.send(TuiCommand::SubmitPrompt(args.trim().to_string()));
            }
        }
        "heapdump" => {
            let cwd = cfg.lock().await.cwd.clone();
            let msg_count = messages.lock().await.len();
            let bg_count = BgManager::new().active_running_count();
            let frozen_count = kraut_core::FrozenManager::new().list().len();
            let ov_count = last_overlay_files.lock().ok().map(|v| v.len()).unwrap_or(0);
            let out_path = dirs::home_dir()
                .unwrap_or_else(|| cwd.clone())
                .join(".kraut")
                .join("tmp")
                .join(format!("heapdump-{}.json", chrono::Utc::now().timestamp()));
            let payload = serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "cwd": cwd.display().to_string(),
                "messages": msg_count,
                "active_bg_count": bg_count,
                "frozen_snapshots": frozen_count,
                "overlay_files": ov_count,
                "max_concurrent_subagents": kraut_core::current_max_concurrent_subagents(),
                "timestamp": chrono::Utc::now().to_rfc3339(),
            });
            let written = out_path
                .parent()
                .map(std::fs::create_dir_all)
                .transpose()
                .and_then(|_| serde_json::to_vec_pretty(&payload).map_err(std::io::Error::other))
                .and_then(|bytes| std::fs::write(&out_path, bytes));
            match written {
                Ok(()) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                        "Wrote runtime memory/state snapshot (no raw allocator heap profiler in safe Rust) to {}",
                        out_path.display()
                    ))));
                }
                Err(e) => {
                    let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                        "Failed to write heapdump snapshot: {e}"
                    ))));
                }
            }
        }
        "bug" | "share" | "feedback" => {
            let sid = session.lock().await.session_id.clone();
            let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                "Report bugs or feedback at https://github.com/fschutt/kraut-code/issues (session: {sid})."
            ))));
        }
        _ => {
            if let Some(skill_prompt) = skill_prompt_for(&name, args) {
                let _ = cmd_tx.send(TuiCommand::SubmitPrompt(skill_prompt));
            } else if let Some(def) = find_command(&name) {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::System(format!(
                    "/{} ({}) — {} (not applicable in local CLI mode)",
                    def.name,
                    def.category.label(),
                    def.description
                ))));
            } else {
                let _ = ev_tx.send(TuiEvent::AppendEntry(TranscriptEntry::Error(format!(
                    "Unknown slash command: /{name} (type /help)"
                ))));
            }
        }
    }
}

fn build_slash_items(plugins: &[kraut_core::LoadedPlugin], cwd: &Path) -> Vec<SlashItem> {
    let mut items: Vec<SlashItem> = all_commands()
        .iter()
        .filter(|c| !c.hidden)
        .map(|c| {
            SlashItem::new(
                format!("/{}", c.name),
                c.arg_hint.unwrap_or(""),
                c.description,
                c.category.label(),
            )
        })
        .collect();
    for p in plugins {
        for c in &p.commands {
            items.push(SlashItem::new(
                format!("/{}:{}", p.name, c.name),
                "",
                c.description.clone(),
                format!("Plugin: {}", p.name),
            ));
        }
        for s in &p.skills {
            items.push(SlashItem::new(
                format!("/{}:{}", p.name, s.name),
                "",
                s.description.clone(),
                format!("Skill: {}", p.name),
            ));
        }
    }
    for s in kraut_core::discover_external_skills(cwd) {
        items.push(SlashItem::new(
            format!("/{}", s.name),
            "",
            s.description,
            "Skill (OMP/Pi)".to_string(),
        ));
    }
    items
}

fn build_model_items(registry: &ProviderRegistry) -> Vec<ProviderModelItem> {
    let mut out = Vec::new();
    for p in registry.list_providers() {
        for m in p.models {
            let pricing = kraut_core::lookup_pricing(&p.id, &m);
            let prof = kraut_core::profile_for_model(&p.id, &m);
            out.push(ProviderModelItem {
                provider: p.id.clone(),
                model_id: m.clone(),
                display_name: m,
                authenticated: p.configured,
                context_window: Some(format!("{}k", pricing.context_window / 1_000)),
                pricing: Some(pricing.format_compact_price()),
                description: Some(format!("{} · {}", p.display_name, prof.note)),
            });
        }
    }
    out
}

fn build_session_items(cwd: &Path) -> Vec<SessionItem> {
    let mut items: Vec<SessionItem> = kraut_core::FrozenManager::new()
        .list_for_cwd(cwd)
        .into_iter()
        .map(|snap| {
            let label = snap.label.clone().unwrap_or_else(|| snap.id.clone());
            let preview = snap
                .messages
                .last()
                .map(|m| m.text().chars().take(60).collect())
                .unwrap_or_default();
            SessionItem {
                id: snap.id,
                title: format!("[frozen] {label}"),
                preview,
                message_count: snap.messages.len(),
                updated_at: snap.frozen_at.format("%Y-%m-%d %H:%M").to_string(),
                cwd: snap.cwd.display().to_string(),
                model: snap.model,
            }
        })
        .collect();
    items.extend(
        SessionStore::list_for_cwd(cwd)
            .into_iter()
            .map(|s| SessionItem {
                id: s.session_id,
                title: s.title.unwrap_or_else(|| s.preview.clone()),
                preview: s.preview,
                message_count: s.message_count,
                updated_at: s.updated.format("%Y-%m-%d %H:%M").to_string(),
                cwd: cwd.display().to_string(),
                model: None,
            }),
    );
    items
}

fn provider_display_name(registry: &ProviderRegistry, id: &str) -> String {
    registry
        .list_providers()
        .into_iter()
        .find(|p| p.id == id)
        .map(|p| p.display_name)
        .unwrap_or_else(|| id.to_string())
}

fn shorten_home(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn to_effort_view(e: EffortLevel) -> EffortLevelView {
    match e {
        EffortLevel::Low => EffortLevelView::Low,
        EffortLevel::Medium => EffortLevelView::Medium,
        EffortLevel::High => EffortLevelView::High,
        EffortLevel::XHigh => EffortLevelView::XHigh,
        EffortLevel::Max => EffortLevelView::Max,
    }
}

fn from_effort_view(e: EffortLevelView) -> EffortLevel {
    match e {
        EffortLevelView::Low => EffortLevel::Low,
        EffortLevelView::Medium => EffortLevel::Medium,
        EffortLevelView::High => EffortLevel::High,
        EffortLevelView::XHigh => EffortLevel::XHigh,
        EffortLevelView::Max => EffortLevel::Max,
    }
}

fn to_mode_view(m: PermissionMode) -> PermissionModeView {
    match m {
        PermissionMode::Manual => PermissionModeView::Manual,
        PermissionMode::AcceptEdits => PermissionModeView::AcceptEdits,
        PermissionMode::Auto => PermissionModeView::Auto,
        PermissionMode::Plan => PermissionModeView::Plan,
        PermissionMode::DontAsk => PermissionModeView::DontAsk,
        PermissionMode::BypassPermissions => PermissionModeView::BypassPermissions,
    }
}

fn from_mode_view(m: PermissionModeView) -> PermissionMode {
    match m {
        PermissionModeView::Manual => PermissionMode::Manual,
        PermissionModeView::AcceptEdits => PermissionMode::AcceptEdits,
        PermissionModeView::Auto => PermissionMode::Auto,
        PermissionModeView::Plan => PermissionMode::Plan,
        PermissionModeView::DontAsk => PermissionMode::DontAsk,
        PermissionModeView::BypassPermissions => PermissionMode::BypassPermissions,
    }
}

fn build_background_items(cwd: &Path) -> Vec<BackgroundItem> {
    let mut items: Vec<BackgroundItem> = Vec::new();
    let now = chrono::Utc::now();
    let bg_records = BgManager::new().list();
    let bg_ids: std::collections::HashSet<&str> =
        bg_records.iter().map(|r| r.id.as_str()).collect();
    for r in &bg_records {
        let elapsed_secs = r.elapsed_secs.unwrap_or_else(|| {
            u64::try_from(now.signed_duration_since(r.started_at).num_seconds().max(0)).unwrap_or(0)
        });
        let depth = usize::from(
            r.parent_id
                .as_deref()
                .is_some_and(|pid| bg_ids.contains(pid)),
        );
        let label = r
            .name
            .clone()
            .unwrap_or_else(|| r.prompt.chars().take(48).collect());
        let status = match r.status {
            kraut_core::BgStatus::Running => "running",
            kraut_core::BgStatus::Paused => "paused",
            kraut_core::BgStatus::Stopped => "stopped",
            kraut_core::BgStatus::Exited => "exited",
        };
        let effort = r
            .effort
            .as_deref()
            .and_then(|s| s.parse::<EffortLevelView>().ok())
            .unwrap_or(EffortLevelView::High);
        let detail = r
            .pause_reason
            .clone()
            .unwrap_or_else(|| format!("pid {} · {}", r.pid, r.session_id));
        items.push(BackgroundItem {
            id: r.id.clone(),
            parent_id: r.parent_id.clone(),
            depth,
            label,
            status: status.to_string(),
            model: r.model.clone().unwrap_or_else(|| "default".to_string()),
            effort,
            elapsed: tui_v2::format_duration_compact(elapsed_secs),
            detail,
            is_frozen: false,
            is_bg_process: true,
        });
    }
    for snap in kraut_core::FrozenManager::new().list_for_cwd(cwd) {
        let elapsed_secs = snap.elapsed_secs.unwrap_or_else(|| {
            u64::try_from(
                now.signed_duration_since(snap.frozen_at)
                    .num_seconds()
                    .max(0),
            )
            .unwrap_or(0)
        });
        let label = snap.label.clone().unwrap_or_else(|| snap.id.clone());
        let status = snap.status.clone().unwrap_or_else(|| "frozen".to_string());
        let detail = match (&snap.pause_reason, &snap.reset_at) {
            (Some(reason), Some(reset)) => format!("{reason} · {reset}"),
            (Some(reason), None) => reason.clone(),
            _ => format!("{} msgs", snap.messages.len()),
        };
        items.push(BackgroundItem {
            id: snap.id,
            parent_id: snap.parent_session_id,
            depth: 0,
            label,
            status,
            model: snap.model.unwrap_or_else(|| "default".to_string()),
            effort: snap
                .effort
                .map(to_effort_view)
                .unwrap_or(EffortLevelView::High),
            elapsed: tui_v2::format_duration_compact(elapsed_secs),
            detail,
            is_frozen: true,
            is_bg_process: false,
        });
    }
    items
}

fn send_api_error_modal(
    tx: &mpsc::UnboundedSender<TuiEvent>,
    provider: &str,
    message: &str,
    kind_override: Option<tui_v2::ApiErrorKind>,
    settings: &Settings,
) {
    let one_line = kraut_core::format_api_error_one_line(provider, message);
    let kind = kind_override.unwrap_or_else(|| tui_v2::ApiErrorKind::classify(&one_line));
    if kind_override.is_none() && kind == tui_v2::ApiErrorKind::Auth {
        kraut_config::mark_key_stale(provider, &one_line);
    }
    let selected = match kind {
        tui_v2::ApiErrorKind::RateLimit => 2,
        _ => 0,
    };
    let warnings = build_key_warnings(provider, settings);
    let _ = tx.send(TuiEvent::OpenModal(ActiveModal::ApiErrorModal {
        kind,
        provider: provider.to_string(),
        message: one_line,
        warnings,
        selected,
        key_input: String::new(),
        entering_key: false,
    }));
}

fn build_key_warnings(provider: &str, settings: &Settings) -> Vec<String> {
    let mut warnings = Vec::new();
    let stored = kraut_config::list_keys_for_provider(provider);
    let stale_count = stored
        .iter()
        .filter(|k| k.status != kraut_config::KeyStatus::Active)
        .count();
    let active_count = stored.len().saturating_sub(stale_count);
    if stored.len() > 1 {
        warnings.push(format!(
            "{} keys stored for '{provider}' ({active_count} active, {stale_count} stale) — press [4] to choose",
            stored.len()
        ));
    } else if stale_count > 0 {
        warnings.push(format!(
            "Active keyring key for '{provider}' is marked stale — paste a new token or run `kraut auth prune`"
        ));
    } else if active_count > 0 {
        warnings.push(format!(
            "Active key already stored in keyring for '{provider}' ({})",
            stored[0].masked
        ));
    }

    let loose = kraut_config::discover_loose_keys(settings);
    let mismatches = loose.iter().filter(|d| d.mismatch).count();
    let plaintext_files = loose.iter().filter(|d| d.is_plaintext_file).count();
    let unimported = loose.iter().filter(|d| !d.already_in_keyring).count();
    if mismatches > 0 {
        warnings.push(format!(
            "{mismatches} key(s) look mismatched with their env var/file — press [4] to inspect"
        ));
    }
    if plaintext_files > 0 {
        warnings.push(format!(
            "{plaintext_files} plaintext key file(s) found on disk — import via `kraut auth import --remove-file`"
        ));
    } else if unimported > 0 {
        warnings.push(format!(
            "{unimported} loose key(s) in env/settings not yet in OS keyring — press [4] to manage"
        ));
    }
    warnings
}

fn parse_setting_sources(
    spec: Option<&str>,
    restricted: bool,
    safe_mode: bool,
) -> Vec<SettingSource> {
    if restricted || safe_mode {
        return Vec::new();
    }
    match spec {
        None => vec![
            SettingSource::User,
            SettingSource::Project,
            SettingSource::Local,
        ],
        Some(s) => s
            .split(',')
            .filter_map(|p| p.parse::<SettingSource>().ok())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::split_shell_args;

    #[test]
    fn split_shell_args_handles_quotes_and_escapes() {
        assert_eq!(
            split_shell_args("run -- 'cargo test'").unwrap(),
            vec!["run", "--", "cargo test"]
        );
        assert_eq!(
            split_shell_args(r#"node add "me@host" --name my\ box "" ''"#).unwrap(),
            vec!["node", "add", "me@host", "--name", "my box", "", ""]
        );
        assert_eq!(
            split_shell_args(r#"run -- "say \"hi\" \\ \$x \n""#).unwrap(),
            vec!["run", "--", r#"say "hi" \ $x \n"#]
        );
        assert_eq!(split_shell_args(r"'a\b'").unwrap(), vec![r"a\b"]);
        assert!(split_shell_args("run 'unterminated").is_err());
        assert!(split_shell_args(r#"run "unterminated"#).is_err());
        assert!(split_shell_args(r"run trailing\").is_err());
        assert!(split_shell_args(r#"run "trailing\"#).is_err());
    }
}
