use crate::cli::{
    AuthCommands, AutoModeCommands, Cli, Commands, DaemonCommands, EngineCommands,
    MarketplaceCommands, McpCommands, PluginCommands, ProviderCommands, SelfHostedRunnerCommands,
    SignCommands,
};
use kraut_config::{McpConfig, McpServerConfig, Settings, resolve_api_key};
use kraut_core::session::{SessionStore, project_dir};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

fn write_stdout_fmt(args: std::fmt::Arguments<'_>, newline: bool) -> std::io::Result<bool> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let res = if newline {
        writeln!(out, "{args}")
    } else {
        write!(out, "{args}")
    };
    match res.and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(false),
        Err(e) => Err(e),
    }
}

macro_rules! out_ln {
    () => {
        write_stdout_fmt(format_args!(""), true)?
    };
    ($($arg:tt)*) => {
        write_stdout_fmt(format_args!($($arg)*), true)?
    };
}

macro_rules! out_raw {
    ($($arg:tt)*) => {
        write_stdout_fmt(format_args!($($arg)*), false)?
    };
}

/// Dispatch and execute any top-level CLI subcommand.
pub async fn handle_subcommand(
    cmd: &Commands,
    cwd: &Path,
    settings: &Settings,
    loaded_paths: &[PathBuf],
    cli: &Cli,
) -> anyhow::Result<()> {
    match cmd {
        Commands::Doctor => cmd_doctor(cwd, settings, loaded_paths, cli),
        Commands::Auth { command } => cmd_auth(command.as_ref(), settings).await,
        Commands::Config { path } => cmd_config(settings, loaded_paths, *path),
        Commands::Sessions { json } => cmd_sessions(cwd, *json),
        Commands::UiRender { script } => {
            let out =
                crate::tui_v2::script::run_ui_script_file(script).map_err(anyhow::Error::msg)?;
            if out.snapshots_written.is_empty() {
                print!("{}", out.last_text);
            } else {
                for p in out.snapshots_written {
                    println!("Wrote {p}");
                }
            }
            Ok(())
        }
        Commands::Agents(args) => {
            let mgr = kraut_core::BgManager::new();
            let items = mgr.list();
            if args.json {
                let _ = out_ln!("{}", serde_json::to_string_pretty(&items)?);
                return Ok(());
            }
            if items.is_empty() {
                let target_cwd = args.cwd.as_deref().unwrap_or(cwd);
                if !out_ln!("No background agents running. Saved sessions:") {
                    return Ok(());
                }
                return cmd_sessions(target_cwd, false);
            }
            for rec in items {
                let name = rec.name.as_deref().unwrap_or("-");
                if !out_ln!(
                    "{}  {:<8}  pid:{:<6}  {:<12}  {}  {}",
                    rec.id,
                    rec.status,
                    rec.pid,
                    name,
                    rec.started_at.format("%Y-%m-%d %H:%M"),
                    rec.prompt
                        .chars()
                        .take(48)
                        .collect::<String>()
                        .replace('\n', " ")
                ) {
                    return Ok(());
                }
            }
            Ok(())
        }
        Commands::Mcp { command } => cmd_mcp(command.as_ref(), cwd, cli),
        Commands::AutoMode { command } => cmd_auto_mode(command, settings),
        Commands::Usage {
            retro,
            max_sessions,
            json,
        } => {
            use std::io::IsTerminal;
            let use_color =
                std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            let log = kraut_core::UsageLog::new();
            if *retro {
                let report = kraut_core::analyze_retro_sessions(*max_sessions);
                let profile = kraut_core::RoutingProfile::from_retro(&report);
                let _ = profile.save_default();
                if *json {
                    let _ = out_ln!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "usage": log.summarize(),
                            "retro": report,
                        }))?
                    );
                } else {
                    if !out_ln!("{}", log.format_table_colored(use_color)) {
                        return Ok(());
                    }
                    let _ = out_raw!("{}", kraut_core::format_retro_report(&report));
                }
            } else if *json {
                let _ = out_ln!("{}", serde_json::to_string_pretty(&log.summarize())?);
            } else {
                let _ = out_raw!("{}", log.format_table_colored(use_color));
            }
            Ok(())
        }
        Commands::Engine { command } => cmd_engine(command).await,
        Commands::Gui => {
            #[cfg(feature = "gui")]
            {
                kraut_gui::run_gui();
                Ok(())
            }
            #[cfg(not(feature = "gui"))]
            {
                if let Ok(exe) = std::env::current_exe()
                    && let Some(dir) = exe.parent()
                {
                    let sibling = dir.join(if cfg!(windows) {
                        "kraut-gui.exe"
                    } else {
                        "kraut-gui"
                    });
                    if sibling.is_file() {
                        let status = std::process::Command::new(&sibling).status()?;
                        if !status.success() {
                            std::process::exit(status.code().unwrap_or(1));
                        }
                        return Ok(());
                    }
                }
                anyhow::bail!(
                    "This `kraut` binary was built without the `gui` feature.\n\
                     Rebuild as a single binary with GUI: cargo build --release --bin kraut --features gui\n\
                     Or download the GUI-enabled release from https://github.com/fschutt/kraut-code/releases"
                );
            }
        }
        Commands::Backup {
            repo,
            host,
            source,
            id,
            min_size_mb,
            pick,
            delete_local,
            dry_run,
            json,
        } => cmd_backup(
            repo,
            host,
            source.as_deref(),
            id.as_deref(),
            *min_size_mb,
            *pick,
            *delete_local,
            *dry_run,
            *json,
        ),
        Commands::Archive {
            list,
            source,
            id,
            min_size_mb,
            limit,
            pick,
            out,
            no_extract_images,
            json,
            azlin,
            azlin_bucket,
            azlin_region,
        } => {
            cmd_archive(
                *list,
                source.as_deref(),
                id.as_deref(),
                *min_size_mb,
                *limit,
                *pick,
                out.as_deref(),
                !*no_extract_images,
                *json,
                *azlin,
                azlin_bucket.as_deref(),
                azlin_region,
            )
            .await
        }
        Commands::Purge {
            path,
            all,
            dry_run,
            interactive: _,
            yes,
        } => cmd_purge(cwd, path.as_deref(), *all, *dry_run, *yes),
        Commands::Import {
            source,
            dry_run,
            yes: _,
        } => cmd_import(source.as_deref(), *dry_run),
        Commands::Plugin { command } => cmd_plugin(command, cwd, settings),
        Commands::Providers {
            category,
            json,
            command,
        } => match command {
            Some(ProviderCommands::Info {
                provider,
                json: info_json,
            }) => cmd_provider_info(cwd, settings, provider, *info_json || *json),
            None => cmd_providers(cwd, settings, category.as_deref(), *json),
        },
        Commands::Models {
            provider,
            rankings,
            refresh_pricing,
            json,
        } => {
            if *refresh_pricing {
                let cache = kraut_core::refresh_pricing_cache().await?;
                if !out_ln!(
                    "Refreshed pricing cache: {} models saved to {}",
                    cache.models.len(),
                    kraut_core::pricing_cache_path().display()
                ) {
                    return Ok(());
                }
            }
            if *rankings {
                if *json {
                    let rows: Vec<Value> = kraut_core::MODEL_RANKINGS
                        .iter()
                        .map(|r| {
                            json!({
                                "pattern": r.pattern,
                                "name": r.display_name,
                                "coding": r.coding,
                                "reasoning": r.reasoning,
                                "security": r.security,
                                "speed": r.speed,
                                "tier": r.tier,
                                "strengthScore": r.strength_score(),
                            })
                        })
                        .collect();
                    let _ = out_ln!("{}", serde_json::to_string_pretty(&rows)?);
                } else {
                    let _ = out_raw!("{}", kraut_core::format_rankings_table());
                }
                return Ok(());
            }
            cmd_models(cwd, settings, provider.as_deref(), *json)
        }
        Commands::Update {
            check,
            rollback,
            version,
            allow_unsigned,
            no_gui,
            verify_manifest,
            app,
            platform,
        } => {
            cmd_update(
                *check,
                *rollback,
                version.as_deref(),
                *allow_unsigned,
                *no_gui,
                verify_manifest.as_deref(),
                app,
                platform.as_deref(),
            )
            .await
        }
        Commands::Sign { command } => cmd_sign(command),
        Commands::Docs { topic, raw } => {
            if let Some(q) = topic.as_deref() {
                let Some(doc) = kraut_core::find_builtin_doc(q) else {
                    let slugs: Vec<&str> =
                        kraut_core::BUILTIN_DOCS.iter().map(|d| d.slug).collect();
                    anyhow::bail!(
                        "No built-in doc matching '{q}'. Available: {}",
                        slugs.join(", ")
                    );
                };
                if *raw {
                    let _ = out_raw!("{}", doc.markdown);
                } else {
                    let _ = out_raw!("{}", format_doc_for_terminal(doc.markdown));
                }
            } else {
                if !out_ln!("Built-in Kraut Code Documentation\n") {
                    return Ok(());
                }
                for (i, doc) in kraut_core::BUILTIN_DOCS.iter().enumerate() {
                    if !out_ln!("  {}  {:<22}  {}", i + 1, doc.slug, doc.summary) {
                        return Ok(());
                    }
                }
                let _ = out_ln!(
                    "\nView a guide: kraut docs <topic>  (or press /help -> Docs in the TUI)"
                );
            }
            Ok(())
        }
        Commands::SetupToken => {
            println!(
                "Long-lived OAuth tokens require a Claude subscription via the official Claude Code CLI.\n\
                 In Kraut Code, set ANTHROPIC_API_KEY (or another provider key) or write your key to ~/.config/kraut/key."
            );
            Ok(())
        }
        Commands::AcceptProgram { path } => {
            match path {
                Some(p) => println!(
                    "Kraut Code does not maintain a program-approval ledger yet (requested: {}).",
                    p.display()
                ),
                None => println!("No moved or newly installed program changes tracked."),
            }
            Ok(())
        }
        Commands::Attach { id } => {
            let mgr = kraut_core::BgManager::new();
            let Some(rec) = mgr.find(id) else {
                anyhow::bail!("No background agent matching '{id}' (run `kraut agents` to list).");
            };
            println!(
                "Agent {} ({}, session {}). Recent output:\n{}",
                rec.id,
                rec.status,
                rec.session_id,
                mgr.read_logs(&rec.id, 40).unwrap_or_default()
            );
            println!(
                "To continue interactively: kraut --resume={}",
                rec.session_id
            );
            Ok(())
        }
        Commands::Logs { id } => {
            let mgr = kraut_core::BgManager::new();
            let output = mgr.read_logs(id, 100)?;
            print!("{output}");
            Ok(())
        }
        Commands::Respawn { id, all } => {
            let mgr = kraut_core::BgManager::new();
            let exe = std::env::current_exe()?;
            let targets: Vec<_> = if *all {
                mgr.list()
            } else if let Some(target_id) = id {
                mgr.find(target_id).into_iter().collect()
            } else {
                anyhow::bail!("Specify an agent ID or pass --all.");
            };
            if targets.is_empty() {
                println!("No matching background agents found.");
                return Ok(());
            }
            for rec in targets {
                if rec.status == kraut_core::BgStatus::Running {
                    let _ = mgr.stop(&rec.id);
                }
                let args = vec![
                    "--print".into(),
                    "--output-format".into(),
                    "stream-json".into(),
                    format!("--resume={}", rec.session_id),
                    rec.prompt.clone(),
                ];
                let new_rec = mgr.spawn(
                    &exe,
                    &args,
                    &rec.cwd,
                    &rec.session_id,
                    rec.name.as_deref(),
                    &rec.prompt,
                    rec.model.as_deref(),
                    rec.worktree.as_deref(),
                )?;
                println!(
                    "Respawned {} -> {} (pid {})",
                    rec.id, new_rec.id, new_rec.pid
                );
            }
            Ok(())
        }
        Commands::Rm { id, .. } => {
            let mgr = kraut_core::BgManager::new();
            let rec = mgr.remove(id, false)?;
            if let Some(wt) = &rec.worktree {
                match kraut_core::remove_worktree(wt, false) {
                    Ok(()) => println!("Removed worktree {}", wt.display()),
                    Err(e) => eprintln!("Warning: kept worktree {}: {e}", wt.display()),
                }
            }
            println!(
                "Removed background agent {} (conversation kept: kraut --resume={})",
                rec.id, rec.session_id
            );
            Ok(())
        }
        Commands::Stop { id } => {
            let mgr = kraut_core::BgManager::new();
            let rec = mgr.stop(id)?;
            println!("Stopped background agent {} (pid {})", rec.id, rec.pid);
            Ok(())
        }
        Commands::Install { target, force: _ } => {
            let ver = target.as_deref().unwrap_or("latest");
            println!(
                "Current version: v{}\n\
                 To install Kraut Code ({ver}): curl -fsSL https://krautcode.app/install.sh | sh",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        Commands::Ultrareview { target, .. } => {
            println!(
                "`ultrareview` is an Anthropic-hosted cloud multi-agent review feature and is not available in Kraut Code{}.",
                target
                    .as_deref()
                    .map(|t| format!(" (target: {t})"))
                    .unwrap_or_default()
            );
            Ok(())
        }
        Commands::Gateway { check, config } => {
            println!(
                "`gateway` is an Anthropic enterprise auth/telemetry gateway and is not implemented in Kraut Code (checks: {check:?}, config: {config:?})."
            );
            Ok(())
        }
        Commands::Doc {
            input,
            to_docx,
            to_pdf,
        } => {
            if let Some(out) = to_docx {
                let md = std::fs::read_to_string(input)?;
                let bytes =
                    kraut_core::write_markdown_to_docx(&md, out).map_err(anyhow::Error::msg)?;
                println!(
                    "Wrote {} ({bytes} bytes) via azlin-office-core.",
                    out.display()
                );
            } else if let Some(out) = to_pdf {
                let html = std::fs::read_to_string(input)?;
                let bytes =
                    kraut_core::write_html_to_pdf(&html, out).map_err(anyhow::Error::msg)?;
                println!("Wrote {} ({bytes} bytes) via Azul PDF.", out.display());
            } else if kraut_core::is_html_path(input) {
                let html = std::fs::read_to_string(input)?;
                println!("{}", kraut_core::html_to_markdown(&html));
            } else {
                let md = kraut_core::read_office_as_markdown(input).map_err(anyhow::Error::msg)?;
                println!("{md}");
            }
            Ok(())
        }
        Commands::Ship {
            folder,
            site,
            network,
            proxy,
            percent,
            acme,
            dry_run,
        } => {
            let net = network
                .clone()
                .or_else(|| std::env::var("AZPROXY_NETWORK").ok())
                .filter(|s| !s.trim().is_empty());
            let mut cmd_args = vec![
                "deploy".to_string(),
                folder.display().to_string(),
                "--site".to_string(),
                site.clone(),
            ];
            if let Some(p) = proxy {
                cmd_args.push("--proxy".to_string());
                cmd_args.push(p.clone());
            } else if let Some(ref n) = net {
                cmd_args.push("--network".to_string());
                cmd_args.push(n.clone());
            }
            if let Some(pct) = percent {
                cmd_args.push("--percent".to_string());
                cmd_args.push((*pct).min(100).to_string());
            }
            if *acme {
                cmd_args.push("--acme".to_string());
            }
            println!("azproxy {}", cmd_args.join(" "));
            if *dry_run {
                return Ok(());
            }
            let status = std::process::Command::new("azproxy")
                .args(&cmd_args)
                .status();
            match status {
                Ok(s) if s.success() => Ok(()),
                Ok(s) => anyhow::bail!("azproxy exited with status {s}"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    anyhow::bail!(
                        "`azproxy` not found on PATH. Build/install it from ../azul/libs/azproxy, then re-run `kraut ship --site {site}{}`.",
                        net.as_deref()
                            .map(|n| format!(" --network {n}"))
                            .unwrap_or_default()
                    )
                }
                Err(e) => Err(e.into()),
            }
        }
        Commands::RemoteControl(rc_args) => {
            let host_name = rc_args
                .name
                .clone()
                .or_else(|| std::env::var("HOSTNAME").ok())
                .unwrap_or_else(|| "Kraut Desktop".to_string());
            let placeholder_ticket = uuid::Uuid::new_v4().simple().to_string();
            let offer = kraut_core::generate_pairing_offer(&placeholder_ticket)
                .map_err(anyhow::Error::msg)?;
            let state_path = kraut_core::companion_state_path();
            kraut_core::save_pairing_offer(&offer, &state_path).map_err(anyhow::Error::msg)?;
            let sas = kraut_core::format_code(kraut_core::confirmation_code(
                &offer.secret,
                &placeholder_ticket,
                "pending-phone",
            ));
            let relay = kraut_core::RelaySpec::parse(&rc_args.relay).map_err(anyhow::Error::msg)?;
            let offer_text = offer.to_text();
            println!("Kraut Remote Control (custom protocol over azlin-review-link / iroh)");
            println!("  ALPN:       {}", kraut_core::KRAUT_ALPN);
            println!("  Relay:      {}", relay.label());
            if relay == kraut_core::RelaySpec::DefaultN0 {
                println!(
                    "  Warning:    'default' uses n0's public relay (testing only; prefer --relay off or your own https:// relay)."
                );
            }
            println!("  Host name:  {host_name}");
            println!("  SAS code:   {sas}");
            println!("  Offer:      {offer_text}");
            println!("  Saved to:   {}", state_path.display());
            println!();
            match kraut_core::QrCode::encode(offer_text.as_bytes()) {
                Ok(qr) => {
                    println!(
                        "Scan with AzCompanion / Kraut mobile (QR v{}-M, {}x{}):",
                        qr.version(),
                        qr.size(),
                        qr.size()
                    );
                    for line in kraut_core::render_qr_half_blocks(&qr) {
                        println!("  {line}");
                    }
                    println!();
                }
                Err(e) => {
                    println!("(QR omitted: {e} — paste the azrv2 offer text above)");
                }
            }
            println!(
                "Reuses azlin-review-link pairing ({}, magic 0x{:02X}, v{}, extension tags 27..=34).",
                kraut_core::OFFER_PREFIX,
                kraut_core::COMPANION_MAGIC,
                kraut_core::COMPANION_WIRE_VERSION
            );
            println!(
                "For a live dialing iroh ticket, open `kraut gui` and click Pair Mobile (LAN)."
            );
            Ok(())
        }
        Commands::Daemon { command, .. } => {
            match command.as_ref() {
                Some(DaemonCommands::Status) => {
                    println!(
                        "Kraut Code daemon is not running (on-demand daemon not yet implemented)."
                    );
                }
                _ => {
                    println!(
                        "The background supervisor `daemon` command is not yet implemented in Kraut Code."
                    );
                }
            }
            Ok(())
        }
        Commands::SelfHostedRunner(args) => {
            let sub = match args.command.as_ref() {
                Some(SelfHostedRunnerCommands::Setup { .. }) => "setup",
                Some(SelfHostedRunnerCommands::Doctor { .. }) => "doctor",
                Some(SelfHostedRunnerCommands::Orchestrator { .. }) => "orchestrator",
                Some(SelfHostedRunnerCommands::DecodeToken { .. }) => "decode-token",
                None => "runner",
            };
            println!(
                "`self-hosted-runner {sub}` is an Anthropic-hosted cloud runner feature and is not available in Kraut Code."
            );
            Ok(())
        }
        Commands::Project { .. } => {
            println!("`kraut project purge` is now `kraut purge`.");
            Ok(())
        }
    }
}

fn cmd_doctor(
    cwd: &Path,
    settings: &Settings,
    loaded_paths: &[PathBuf],
    cli: &Cli,
) -> anyhow::Result<()> {
    if !out_ln!("Kraut Code v{}", env!("CARGO_PKG_VERSION"))
        || !out_ln!("Website: https://krautcode.app")
        || !out_ln!(
            "Platform: {}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
        || !out_ln!("CWD: {}", cwd.display())
        || !out_ln!("Settings loaded ({}):", loaded_paths.len())
    {
        return Ok(());
    }
    for p in loaded_paths {
        if !out_ln!("  ✓ {}", p.display()) {
            return Ok(());
        }
    }
    if let Some(home) = dirs::home_dir() {
        for dir in [".claude", ".kraut"] {
            let p = home.join(dir);
            let status = if p.is_dir() { "✓" } else { "·" };
            if !out_ln!("Config dir {status} {}", p.display()) {
                return Ok(());
            }
        }
    }
    let auth_ok = match resolve_api_key(settings) {
        Ok(k) => out_ln!(
            "Auth (Anthropic): ✓ configured ({})",
            kraut_config::mask_key(&k)
        ),
        Err(e) => out_ln!("Auth (Anthropic): ✗ {e}"),
    };
    if !auth_ok {
        return Ok(());
    }
    let registry = kraut_core::ProviderRegistry::new(cwd, settings.clone());
    let detected_providers: Vec<String> = registry
        .list_providers()
        .into_iter()
        .filter_map(|p| {
            let desc = kraut_config::builtin_provider(&p.id);
            let custom = registry.providers_file().get(&p.id);
            let src = kraut_config::describe_auth_source(desc, custom, settings)?;
            (src != "local").then(|| format!("{} ({src})", p.id))
        })
        .collect();
    if !detected_providers.is_empty()
        && !out_ln!("Configured providers: {}", detected_providers.join(", "))
    {
        return Ok(());
    }
    let mcp = McpConfig::load(cwd, cli.strict_mcp_config, &cli.mcp_config);
    if !out_ln!("MCP servers configured: {}", mcp.mcp_servers.len()) {
        return Ok(());
    }
    let sessions = SessionStore::list_for_cwd(cwd);
    if !out_ln!("Sessions for this directory: {}", sessions.len()) {
        return Ok(());
    }
    let sb = kraut_core::sandbox_status();
    let _ = out_ln!(
        "Sandbox: {} (mode: {}, {} secret path(s) hidden, {} env var(s) scrubbed)",
        sb.backend.label(),
        sb.mode.as_str(),
        sb.hidden_paths.len(),
        sb.scrubbed_env_vars.len()
    );
    Ok(())
}

async fn cmd_auth(command: Option<&AuthCommands>, settings: &Settings) -> anyhow::Result<()> {
    match command {
        None | Some(AuthCommands::Status { .. }) => {
            let text_mode = matches!(command, Some(AuthCommands::Status { text: true, .. }));
            let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let registry = kraut_core::ProviderRegistry::new(&cwd, settings.clone());
            let mut providers = serde_json::Map::new();
            let mut configured_list: Vec<(String, String)> = Vec::new();
            let mut any_remote_configured = false;

            for p in registry.list_providers() {
                let desc = kraut_config::builtin_provider(&p.id);
                let custom = registry.providers_file().get(&p.id);
                let auth_src = kraut_config::describe_auth_source(desc, custom, settings);
                let is_configured = p.configured;
                if is_configured
                    && let Some(ref src) = auth_src
                    && src != "local"
                {
                    any_remote_configured = true;
                }
                if let Some(ref src) = auth_src {
                    configured_list.push((p.id.clone(), src.clone()));
                }
                providers.insert(
                    p.id,
                    json!({
                        "configured": is_configured,
                        "source": auth_src,
                    }),
                );
            }

            let anthropic_src = providers
                .get("anthropic")
                .and_then(|v| v.get("source"))
                .and_then(|v| v.as_str());
            let any_ok = any_remote_configured || anthropic_src.is_some();

            if text_mode {
                if configured_list.is_empty() {
                    if !out_ln!("No API providers configured yet.")
                        || !out_ln!("  Run: kraut auth login --key <YOUR_KEY>")
                    {
                        return Ok(());
                    }
                } else {
                    for (id, src) in &configured_list {
                        if !out_ln!("Provider {id}: configured via {src}") {
                            return Ok(());
                        }
                    }
                }
                let stored = kraut_config::list_all_key_meta();
                let stale = stored
                    .iter()
                    .filter(|k| k.status != kraut_config::KeyStatus::Active)
                    .count();
                let loose = kraut_config::discover_loose_keys(settings);
                let plaintext_files = loose.iter().filter(|d| d.is_plaintext_file).count();
                if stale > 0
                    && !out_ln!(
                        "Warning: {stale} stale keyring key(s) — run `kraut auth prune` to clean up."
                    )
                {
                    return Ok(());
                }
                if plaintext_files > 0
                    && !out_ln!(
                        "Warning: {plaintext_files} plaintext key file(s) found — run `kraut auth scan` or `kraut auth import --remove-file`."
                    )
                {
                    return Ok(());
                }
                if !any_ok {
                    std::process::exit(1);
                }
            } else {
                let payload = json!({
                    "loggedIn": any_ok,
                    "authMethod": if any_ok { "api_key" } else { "none" },
                    "apiProvider": registry.default_provider().unwrap_or("anthropic"),
                    "providers": providers,
                });
                if !out_ln!("{}", serde_json::to_string_pretty(&payload)?) {
                    return Ok(());
                }
                if !any_ok {
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        Some(AuthCommands::Login {
            provider,
            key,
            label,
            claudeai,
            console,
            email: _,
            sso,
        }) => {
            if let Some(k) = key {
                let detected = kraut_config::detect_provider_from_key(k);
                let canonical = match provider {
                    Some(p) => {
                        let c = kraut_config::canonical_provider_id(p);
                        if let Some(d) = detected
                            && d != c
                        {
                            eprintln!(
                                "Warning: key prefix looks like '{d}' (not '{c}'). Saving under '{c}' as requested."
                            );
                        }
                        c
                    }
                    None => detected.unwrap_or("anthropic").to_string(),
                };
                let existing = kraut_config::list_keys_for_provider(&canonical);
                let lbl = label.as_deref().unwrap_or("default");
                if !existing.is_empty() && lbl == "default" {
                    println!(
                        "Note: replacing active key '{}' for '{canonical}' (pass --label <name> to keep multiple).",
                        existing
                            .iter()
                            .find(|m| m.active)
                            .map(|m| m.masked.as_str())
                            .unwrap_or("existing")
                    );
                }
                kraut_config::save_labeled_key(&canonical, lbl, k, true)
                    .map_err(anyhow::Error::msg)?;
                let auto_note = if provider.is_none() && detected.is_some() {
                    " (auto-detected from prefix)"
                } else {
                    ""
                };
                let shadowing: Vec<String> = kraut_config::discover_loose_keys(settings)
                    .into_iter()
                    .filter(|d| d.expected_provider == canonical && !d.is_plaintext_file)
                    .map(|d| d.source)
                    .collect();
                println!(
                    "Stored {} for '{canonical}' [label={lbl}]{auto_note} in OS keyring (service: kraut-code).",
                    kraut_config::mask_key(k)
                );
                if !shadowing.is_empty() {
                    eprintln!(
                        "Warning: {} currently takes precedence over the OS keyring. Unset it so the keyring key is used.",
                        shadowing.join(", ")
                    );
                }
                return Ok(());
            }
            let canonical = provider
                .as_deref()
                .map(kraut_config::canonical_provider_id)
                .unwrap_or_else(|| "anthropic".to_string());
            if *claudeai || *sso {
                println!(
                    "Browser OAuth / Claude subscription login is managed by the official Claude Code CLI.\n\
                     In Kraut Code, store an API key in your OS keyring with:"
                );
            } else if *console {
                println!("Store your Anthropic Console API key in your OS keyring:");
            } else {
                println!("Store an API key for '{canonical}' in your OS keyring:");
            }
            println!("  kraut auth login --key <YOUR_KEY>   (auto-detects provider from prefix)");
            println!("  kraut auth scan                     (inspect keyring, stale & loose keys)");
            println!(
                "  kraut auth import --remove-file     (move plaintext keyfiles into keyring)"
            );
            Ok(())
        }
        Some(AuthCommands::Scan { json: as_json }) => {
            let stored = kraut_config::list_all_key_meta();
            let loose = kraut_config::discover_loose_keys(settings);
            if *as_json {
                let _ = out_ln!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "keyring": stored,
                        "loose": loose,
                    }))?
                );
                return Ok(());
            }
            if !out_ln!("OS Keyring Keys ({}):", stored.len()) {
                return Ok(());
            }
            if stored.is_empty()
                && !out_ln!("  (none tracked yet — run `kraut auth login --key <TOKEN>`)")
            {
                return Ok(());
            }
            for k in &stored {
                let role = if k.active { "active" } else { "standby" };
                if !out_ln!(
                    "  • {:<12} [{:<8}] {:<16} {}  ({})",
                    k.provider,
                    k.label,
                    k.masked,
                    role,
                    k.status
                ) {
                    return Ok(());
                }
                if let Some(err) = &k.last_error
                    && !out_ln!("      last error: {err}")
                {
                    return Ok(());
                }
            }
            if !out_ln!("\nLoose Keys Outside Keyring ({}):", loose.len()) {
                return Ok(());
            }
            if loose.is_empty() && !out_ln!("  ✓ none found in env vars, settings.env, or keyfiles")
            {
                return Ok(());
            }
            for d in &loose {
                let det = d
                    .detected_provider
                    .as_deref()
                    .unwrap_or(&d.expected_provider);
                let mut flags = Vec::new();
                if d.mismatch {
                    flags.push(format!("MISMATCH: expected '{}'", d.expected_provider));
                }
                if d.already_in_keyring {
                    flags.push("already in keyring".to_string());
                }
                if d.is_plaintext_file {
                    flags.push("plaintext file".to_string());
                }
                let flag_str = if flags.is_empty() {
                    String::new()
                } else {
                    format!("  [{}]", flags.join(", "))
                };
                if !out_ln!(
                    "  • {:<30} {:<16} detected={det}{flag_str}",
                    d.source,
                    d.masked
                ) {
                    return Ok(());
                }
            }
            if !loose.is_empty() {
                let _ = out_ln!(
                    "\nTo move loose keys safely into your OS keyring:\n  kraut auth import --source <SOURCE> [--remove-file]"
                );
            }
            Ok(())
        }
        Some(AuthCommands::Import {
            source,
            provider,
            remove_file,
        }) => {
            let loose = kraut_config::discover_loose_keys(settings);
            let target_source = match source {
                Some(s) => s.clone(),
                None => {
                    let Some(first) = loose.iter().find(|d| !d.already_in_keyring) else {
                        let _ = out_ln!("No unimported loose keys found.");
                        return Ok(());
                    };
                    if loose.len() > 1 {
                        if !out_ln!("Multiple loose keys found — specify one with --source:") {
                            return Ok(());
                        }
                        for d in &loose {
                            let det = d
                                .detected_provider
                                .as_deref()
                                .unwrap_or(&d.expected_provider);
                            if !out_ln!("  • {} ({}, detected={det})", d.source, d.masked) {
                                return Ok(());
                            }
                        }
                        return Ok(());
                    }
                    first.source.clone()
                }
            };
            let override_canonical = provider.as_deref().map(kraut_config::canonical_provider_id);
            let (prov, masked, removed) = kraut_config::import_loose_key(
                &target_source,
                override_canonical.as_deref(),
                settings,
                *remove_file,
            )
            .map_err(anyhow::Error::msg)?;
            if !out_ln!("Imported {masked} from '{target_source}' into OS keyring under '{prov}'.")
            {
                return Ok(());
            }
            if removed {
                let _ = out_ln!("Removed plaintext key file '{target_source}'.");
            }
            Ok(())
        }
        Some(AuthCommands::Prune { dry_run }) => {
            let removed = kraut_config::prune_stale_keys(*dry_run).map_err(anyhow::Error::msg)?;
            if removed.is_empty() {
                let _ = out_ln!("No stale keys found in OS keyring.");
                return Ok(());
            }
            let prefix = if *dry_run {
                "[dry-run] Would remove"
            } else {
                "Removed"
            };
            if !out_ln!("{prefix} {} stale key(s):", removed.len()) {
                return Ok(());
            }
            for (prov, lbl, masked) in removed {
                if !out_ln!("  • {prov} [{lbl}] ({masked})") {
                    return Ok(());
                }
            }
            Ok(())
        }
        Some(AuthCommands::Logout { provider }) => {
            let canonical = kraut_config::canonical_provider_id(provider);
            kraut_config::delete_api_key(&canonical).map_err(anyhow::Error::msg)?;
            println!("Removed stored API key for '{canonical}' from OS keyring.");
            if canonical == "anthropic"
                && let Some(home) = dirs::home_dir()
            {
                let key_path = home.join(".config/kraut/key");
                if key_path.is_file() {
                    std::fs::remove_file(&key_path)?;
                    println!("Removed {}", key_path.display());
                }
            }
            Ok(())
        }
        Some(AuthCommands::Web3Login {
            provider,
            address,
            signature,
            token,
            description,
        }) => {
            cmd_auth_web3_login(
                provider,
                address,
                signature.as_deref(),
                token.as_deref(),
                description,
            )
            .await
        }
        Some(AuthCommands::X402Budget {
            monthly_usd,
            max_query_usd,
        }) => cmd_x402_budget(monthly_usd.as_deref(), max_query_usd.as_deref()),
    }
}

async fn cmd_auth_web3_login(
    provider: &str,
    address: &str,
    signature_opt: Option<&str>,
    token_opt: Option<&str>,
    description: &str,
) -> anyhow::Result<()> {
    let canonical = kraut_config::canonical_provider_id(provider);
    if canonical != "venice" {
        anyhow::bail!(
            "Programmatic Web3 key minting currently supports 'venice' (got '{canonical}'). \
             For PPQ or NanoGPT, use `kraut gui` crypto top-up popup or `kraut auth login --key <KEY>`."
        );
    }

    let (token, signature) = if let (Some(tok), Some(sig)) = (token_opt, signature_opt) {
        (tok.to_string(), sig.to_string())
    } else {
        let ch = kraut_core::request_web3_key_challenge(address).await?;
        if let Some(sig) = signature_opt {
            (ch.token, sig.to_string())
        } else if let Some((sig, signer)) =
            kraut_core::sign_message_with_local_wallet(&ch.message).await
        {
            println!("Signed Venice challenge via local wallet '{signer}'.");
            (ch.token, sig)
        } else {
            println!("Venice Web3 challenge issued for {address}.");
            println!("No local EVM signer found (checked KRAUT_EVM_SIGNER, `cast`, `purl`).");
            println!("Sign this message with your wallet (MetaMask/Rabby/Ledger):\n");
            println!("{}\n", ch.message);
            println!("Then finish minting with:");
            println!(
                "  kraut auth web3-login --provider venice --address {address} --token '{}' --signature <0xSIG>",
                ch.token
            );
            return Ok(());
        }
    };

    let api_key =
        kraut_core::mint_venice_web3_key(address, &token, &signature, description).await?;
    let masked = kraut_config::mask_key(&api_key);
    kraut_config::set_api_key("venice", &api_key).map_err(anyhow::Error::msg)?;
    println!("Minted Venice API key ({masked}) and stored securely in OS keyring.");
    println!("Use it with: kraut --model venice:z-ai-glm-5-3");
    Ok(())
}

fn cmd_x402_budget(monthly_usd: Option<&str>, max_query_usd: Option<&str>) -> anyhow::Result<()> {
    let mut ledger = kraut_core::X402BudgetLedger::load_default();
    let mut changed = false;
    if let Some(m) = monthly_usd {
        let micros = kraut_core::parse_usd_to_micros(m)
            .ok_or_else(|| anyhow::anyhow!("Invalid --monthly-usd amount: '{m}'"))?;
        ledger.monthly_cap_micros = micros;
        changed = true;
    }
    if let Some(q) = max_query_usd {
        let micros = kraut_core::parse_usd_to_micros(q)
            .ok_or_else(|| anyhow::anyhow!("Invalid --max-query-usd amount: '{q}'"))?;
        ledger.per_query_cap_micros = micros;
        changed = true;
    }
    if changed {
        ledger.save_default()?;
    }
    let month = kraut_core::x402_budget::current_utc_month();
    println!(
        "x402 Budget Ledger ({})",
        kraut_core::x402_budget_path().display()
    );
    println!(
        "  Month ({month}):  ${} settled · ${} held",
        kraut_core::format_micros(ledger.spent_in_month(&month)),
        kraut_core::format_micros(ledger.held_in_month(&month)),
    );
    println!(
        "  Monthly cap:      ${} USDC",
        kraut_core::format_micros(ledger.monthly_cap_micros)
    );
    println!(
        "  Max per query:    ${} USDC",
        kraut_core::format_micros(ledger.per_query_cap_micros)
    );
    Ok(())
}

fn cmd_config(
    settings: &Settings,
    loaded_paths: &[PathBuf],
    only_paths: bool,
) -> anyhow::Result<()> {
    if only_paths {
        for p in loaded_paths {
            if !out_ln!("{}", p.display()) {
                return Ok(());
            }
        }
    } else {
        let _ = out_ln!("{}", serde_json::to_string_pretty(settings)?);
    }
    Ok(())
}

fn cmd_sessions(cwd: &Path, as_json: bool) -> anyhow::Result<()> {
    let sessions = SessionStore::list_for_cwd(cwd);
    if as_json {
        let items: Vec<Value> = sessions
            .iter()
            .map(|s| {
                json!({
                    "sessionId": s.session_id,
                    "path": s.path,
                    "updated": s.updated,
                    "messageCount": s.message_count,
                    "preview": s.preview,
                })
            })
            .collect();
        let _ = out_ln!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }
    if sessions.is_empty() {
        let _ = out_ln!("No sessions found for {}", cwd.display());
    } else {
        for s in sessions {
            let short = &s.session_id[..s.session_id.len().min(8)];
            if !out_ln!(
                "{short}  {:>4} msgs  {}  {}",
                s.message_count,
                s.updated.format("%Y-%m-%d %H:%M"),
                s.preview
            ) {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn mcp_scope_path(cwd: &Path, scope: Option<&str>) -> anyhow::Result<PathBuf> {
    match scope.unwrap_or("local") {
        "user" => dirs::home_dir()
            .map(|h| h.join(".claude.json"))
            .ok_or_else(|| anyhow::anyhow!("cannot resolve home directory")),
        "project" => Ok(cwd.join(".mcp.json")),
        "local" => Ok(cwd.join(".claude").join("mcp.json")),
        other => anyhow::bail!("invalid scope '{other}' (expected: local, user, project)"),
    }
}

fn read_json_object(path: &Path) -> anyhow::Result<serde_json::Map<String, Value>> {
    if !path.is_file() {
        return Ok(serde_json::Map::new());
    }
    let text = std::fs::read_to_string(path)?;
    let val: Value = serde_json::from_str(&text)?;
    Ok(val.as_object().cloned().unwrap_or_default())
}

fn write_json_object(path: &Path, obj: &serde_json::Map<String, Value>) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(obj.clone()))?;
    std::fs::write(path, format!("{text}\n"))?;
    Ok(())
}

fn upsert_mcp_server(path: &Path, name: &str, cfg: &McpServerConfig) -> anyhow::Result<()> {
    let mut root = read_json_object(path)?;
    let servers = root
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    let Some(map) = servers.as_object_mut() else {
        anyhow::bail!("{}: 'mcpServers' is not a JSON object", path.display());
    };
    map.insert(name.to_string(), serde_json::to_value(cfg)?);
    write_json_object(path, &root)
}

fn remove_mcp_server(path: &Path, name: &str) -> anyhow::Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let mut root = read_json_object(path)?;
    let removed = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|m| m.remove(name))
        .is_some();
    if removed {
        write_json_object(path, &root)?;
    }
    Ok(removed)
}

fn parse_kv_pairs(items: &[String], sep: char) -> anyhow::Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for item in items {
        let Some((k, v)) = item.split_once(sep) else {
            anyhow::bail!("invalid entry '{item}' (expected key{sep}value)");
        };
        map.insert(k.trim().to_string(), v.trim().to_string());
    }
    Ok(map)
}

fn cmd_mcp(command: Option<&McpCommands>, cwd: &Path, cli: &Cli) -> anyhow::Result<()> {
    match command {
        None | Some(McpCommands::List) => {
            let mcp = McpConfig::load(cwd, cli.strict_mcp_config, &cli.mcp_config);
            if mcp.mcp_servers.is_empty() {
                let _ = out_ln!("No MCP servers configured.");
                return Ok(());
            }
            for (name, cfg) in &mcp.mcp_servers {
                let keep_going = match cfg {
                    McpServerConfig::Stdio { command, args, .. } => {
                        let cmdline = if args.is_empty() {
                            command.clone()
                        } else {
                            format!("{command} {}", args.join(" "))
                        };
                        out_ln!("{name}: stdio  {cmdline}")
                    }
                    McpServerConfig::Http { transport, url, .. } => {
                        out_ln!("{name}: {transport}  {url}")
                    }
                };
                if !keep_going {
                    return Ok(());
                }
            }
            Ok(())
        }
        Some(McpCommands::Get { name }) => {
            let mcp = McpConfig::load(cwd, cli.strict_mcp_config, &cli.mcp_config);
            match mcp.mcp_servers.get(name) {
                Some(cfg) => {
                    let _ = out_ln!("{}", serde_json::to_string_pretty(cfg)?);
                    Ok(())
                }
                None => anyhow::bail!("MCP server '{name}' not found"),
            }
        }
        Some(McpCommands::Add {
            scope,
            transport,
            env,
            header,
            name,
            command_or_url,
            args,
            web,
            ..
        }) => {
            if *web {
                anyhow::bail!("`--web` claude.ai connectors require the official Claude Code CLI");
            }
            let kind = transport.as_deref().unwrap_or("stdio");
            let server_cfg = match kind {
                "stdio" => McpServerConfig::Stdio {
                    command: command_or_url.clone(),
                    args: args.clone(),
                    env: parse_kv_pairs(env, '=')?,
                },
                "http" | "sse" => McpServerConfig::Http {
                    transport: kind.to_string(),
                    url: command_or_url.clone(),
                    headers: parse_kv_pairs(header, ':')?,
                },
                other => {
                    anyhow::bail!("unsupported transport '{other}' (expected: stdio, http, sse)")
                }
            };
            let path = mcp_scope_path(cwd, scope.as_deref())?;
            upsert_mcp_server(&path, name, &server_cfg)?;
            println!("Added MCP server '{name}' ({kind}) to {}", path.display());
            Ok(())
        }
        Some(McpCommands::AddJson {
            scope, name, json, ..
        }) => {
            let raw = if json == "-" {
                let mut buf = String::new();
                std::io::stdin().read_to_string(&mut buf)?;
                buf
            } else {
                json.clone()
            };
            let server_cfg: McpServerConfig = serde_json::from_str(&raw)?;
            let path = mcp_scope_path(cwd, scope.as_deref())?;
            upsert_mcp_server(&path, name, &server_cfg)?;
            println!("Added MCP server '{name}' to {}", path.display());
            Ok(())
        }
        Some(McpCommands::AddFromClaudeDesktop { scope }) => {
            let Some(home) = dirs::home_dir() else {
                anyhow::bail!("cannot resolve home directory");
            };
            let desktop_cfg =
                home.join("Library/Application Support/Claude/claude_desktop_config.json");
            if !desktop_cfg.is_file() {
                anyhow::bail!(
                    "Claude Desktop config not found at {}",
                    desktop_cfg.display()
                );
            }
            let cfg: McpConfig = serde_json::from_str(&std::fs::read_to_string(&desktop_cfg)?)?;
            let target = mcp_scope_path(cwd, scope.as_deref())?;
            let mut count = 0usize;
            for (name, server) in &cfg.mcp_servers {
                upsert_mcp_server(&target, name, server)?;
                count += 1;
            }
            println!(
                "Imported {count} MCP server(s) from Claude Desktop into {}",
                target.display()
            );
            Ok(())
        }
        Some(McpCommands::Remove { name, scope }) => {
            let candidates: Vec<PathBuf> = match scope.as_deref() {
                Some(s) => vec![mcp_scope_path(cwd, Some(s))?],
                None => vec![
                    mcp_scope_path(cwd, Some("local"))?,
                    mcp_scope_path(cwd, Some("project"))?,
                    mcp_scope_path(cwd, Some("user"))?,
                ],
            };
            let mut removed_any = false;
            for path in candidates {
                if remove_mcp_server(&path, name)? {
                    println!("Removed MCP server '{name}' from {}", path.display());
                    removed_any = true;
                    if scope.is_some() {
                        break;
                    }
                }
            }
            if !removed_any {
                anyhow::bail!("MCP server '{name}' not found");
            }
            Ok(())
        }
        Some(McpCommands::ResetProjectChoices) => {
            let local_settings = cwd.join(".claude").join("settings.local.json");
            if local_settings.is_file() {
                let mut obj = read_json_object(&local_settings)?;
                let mut changed = false;
                for key in [
                    "enabledMcpjsonServers",
                    "disabledMcpjsonServers",
                    "enableAllProjectMcpServers",
                ] {
                    if obj.remove(key).is_some() {
                        changed = true;
                    }
                }
                if changed {
                    write_json_object(&local_settings, &obj)?;
                    println!("Reset project MCP choices in {}", local_settings.display());
                    return Ok(());
                }
            }
            println!("No project MCP server choices found to reset.");
            Ok(())
        }
        Some(McpCommands::Login { name, .. }) => {
            println!("MCP OAuth login is not yet implemented in Kraut Code (server: {name}).");
            Ok(())
        }
        Some(McpCommands::Logout { name }) => {
            println!("MCP OAuth logout is not yet implemented in Kraut Code (server: {name}).");
            Ok(())
        }
        Some(McpCommands::Serve { .. }) => {
            println!("`kraut mcp serve` is not yet implemented in Kraut Code.");
            Ok(())
        }
    }
}

fn default_auto_mode() -> Value {
    json!({
        "environment": [],
        "allow": [
            "Read-only file inspection",
            "Running project tests and type checks"
        ],
        "soft_deny": [
            "Modifying files outside the working directory",
            "Installing global packages"
        ],
        "hard_deny": [
            "Destructive filesystem commands (e.g. rm -rf /)",
            "Reading or exfiltrating credentials and private keys"
        ]
    })
}

fn cmd_auto_mode(command: &AutoModeCommands, settings: &Settings) -> anyhow::Result<()> {
    match command {
        AutoModeCommands::Config => {
            let cfg = settings
                .extra
                .get("autoMode")
                .cloned()
                .unwrap_or_else(default_auto_mode);
            println!("{}", serde_json::to_string_pretty(&cfg)?);
            Ok(())
        }
        AutoModeCommands::Defaults { label } => {
            let mut defaults = default_auto_mode();
            if let Some(prefix) = label.as_deref() {
                let p = prefix.to_ascii_lowercase();
                if let Some(obj) = defaults.as_object_mut() {
                    for (_, val) in obj.iter_mut() {
                        if let Some(arr) = val.as_array_mut() {
                            arr.retain(|item| {
                                item.as_str()
                                    .is_some_and(|s| s.to_ascii_lowercase().starts_with(&p))
                            });
                        }
                    }
                }
            }
            println!("{}", serde_json::to_string_pretty(&defaults)?);
            Ok(())
        }
        AutoModeCommands::Critique { .. } => {
            println!(
                "AI critique of auto mode rules requires an active session; run `kraut` and ask it to review your autoMode config."
            );
            Ok(())
        }
        AutoModeCommands::Reset { yes } => {
            let Some(home) = dirs::home_dir() else {
                anyhow::bail!("cannot resolve home directory");
            };
            let candidates = [
                home.join(".kraut").join("settings.json"),
                home.join(".claude").join("settings.json"),
            ];
            let mut found = Vec::new();
            for p in &candidates {
                if p.is_file() {
                    let obj = read_json_object(p)?;
                    if obj.contains_key("autoMode") {
                        found.push(p.clone());
                    }
                }
            }
            if found.is_empty() {
                println!("No custom autoMode configuration found in user settings.");
                return Ok(());
            }
            if !yes {
                println!("Pass --yes to remove `autoMode` from:");
                for p in &found {
                    println!("  {}", p.display());
                }
                return Ok(());
            }
            for p in found {
                let mut obj = read_json_object(&p)?;
                obj.remove("autoMode");
                write_json_object(&p, &obj)?;
                println!("Removed autoMode from {}", p.display());
            }
            Ok(())
        }
    }
}

fn cmd_purge(
    cwd: &Path,
    path: Option<&Path>,
    all: bool,
    dry_run: bool,
    yes: bool,
) -> anyhow::Result<()> {
    if all && path.is_some() {
        anyhow::bail!("--all cannot be used together with [path]");
    }
    let targets: Vec<PathBuf> = if all {
        let Some(home) = dirs::home_dir() else {
            anyhow::bail!("cannot resolve home directory");
        };
        let projects = home.join(".claude").join("projects");
        if projects.exists() {
            vec![projects]
        } else {
            Vec::new()
        }
    } else {
        let dir = project_dir(path.unwrap_or(cwd));
        if dir.exists() { vec![dir] } else { Vec::new() }
    };

    if targets.is_empty() {
        println!("Nothing to purge.");
        return Ok(());
    }

    for dir in &targets {
        if dry_run {
            println!("Would delete {}", dir.display());
        } else if !yes {
            println!(
                "Would delete {} (re-run with --yes to confirm)",
                dir.display()
            );
        } else {
            std::fs::remove_dir_all(dir)?;
            println!("Deleted {}", dir.display());
        }
    }
    Ok(())
}

fn cmd_import(source: Option<&str>, dry_run: bool) -> anyhow::Result<()> {
    let Some(home) = dirs::home_dir() else {
        anyhow::bail!("cannot resolve home directory");
    };
    let sources: Vec<(&str, PathBuf)> = vec![
        ("codex", home.join(".codex")),
        ("gemini", home.join(".gemini")),
        ("cursor", home.join(".cursor")),
        ("opencode", home.join(".config").join("opencode")),
        ("claude", home.join(".claude")),
    ];
    let filtered: Vec<(&str, PathBuf)> = match source {
        Some(s) => {
            let lower = s.to_ascii_lowercase();
            let matches: Vec<_> = sources
                .into_iter()
                .filter(|(name, _)| *name == lower)
                .collect();
            if matches.is_empty() {
                anyhow::bail!(
                    "unknown import source '{s}' (supported: codex, gemini, cursor, opencode, claude)"
                );
            }
            matches
        }
        None => sources,
    };

    let prefix = if dry_run { "[dry-run] " } else { "" };
    println!("{prefix}Detected agent configurations:");
    let mut found_any = false;
    for (name, path) in filtered {
        if path.exists() {
            found_any = true;
            println!("  ✓ {name}: {}", path.display());
        } else {
            println!("  · {name}: not found ({})", path.display());
        }
    }
    if found_any {
        println!(
            "Note: Kraut Code natively reads ~/.claude/settings.json, ~/.claude.json, CLAUDE.md, and AGENTS.md.\n\
             Automated migration from Codex/Gemini/Cursor/OpenCode is planned."
        );
    }
    Ok(())
}

fn cmd_plugin(command: &PluginCommands, _cwd: &Path, settings: &Settings) -> anyhow::Result<()> {
    match command {
        PluginCommands::List { json, .. } => {
            let mut entries: Vec<Value> = Vec::new();
            for (name, enabled) in &settings.enabled_plugins {
                entries.push(json!({
                    "name": name,
                    "enabled": enabled,
                    "source": "settings.enabledPlugins",
                }));
            }
            if let Some(home) = dirs::home_dir() {
                for rel in [".claude/plugins", ".claude/skills", ".kraut/plugins"] {
                    let dir = home.join(rel);
                    if let Ok(rd) = std::fs::read_dir(&dir) {
                        for entry in rd.flatten() {
                            let p = entry.path();
                            if p.is_dir() {
                                let name = entry.file_name().to_string_lossy().to_string();
                                entries.push(json!({
                                    "name": name,
                                    "path": p,
                                    "source": rel,
                                }));
                            }
                        }
                    }
                }
            }
            if *json {
                let _ = out_ln!("{}", serde_json::to_string_pretty(&entries)?);
            } else if entries.is_empty() {
                let _ = out_ln!("No plugins found.");
            } else {
                for e in entries {
                    let name = e["name"].as_str().unwrap_or("?");
                    let src = e["source"].as_str().unwrap_or("?");
                    if !out_ln!("{name}  ({src})") {
                        return Ok(());
                    }
                }
            }
            Ok(())
        }
        PluginCommands::Validate { path, json, .. } => {
            let mut ok = path.exists();
            let mut errors: Vec<String> = Vec::new();
            if !ok {
                errors.push(format!("path does not exist: {}", path.display()));
            } else if path.is_file() {
                match std::fs::read_to_string(path)
                    .and_then(|t| serde_json::from_str::<Value>(&t).map_err(Into::into))
                {
                    Ok(_) => {}
                    Err(e) => {
                        ok = false;
                        errors.push(format!("invalid JSON: {e}"));
                    }
                }
            } else {
                for candidate in [
                    path.join(".claude-plugin/plugin.json"),
                    path.join("plugin.json"),
                    path.join(".claude-plugin/marketplace.json"),
                    path.join("marketplace.json"),
                ] {
                    if candidate.is_file()
                        && let Err(e) = std::fs::read_to_string(&candidate)
                            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(Into::into))
                    {
                        ok = false;
                        errors.push(format!("{}: invalid JSON: {e}", candidate.display()));
                    }
                }
            }
            if *json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "valid": ok,
                        "path": path,
                        "errors": errors,
                    }))?
                );
            } else if ok {
                println!("Valid: {}", path.display());
            } else {
                for err in &errors {
                    eprintln!("error: {err}");
                }
            }
            if !ok {
                std::process::exit(1);
            }
            Ok(())
        }
        PluginCommands::Marketplace { command } => match command {
            MarketplaceCommands::List { json } => {
                let mut val = json!({});
                if let Some(home) = dirs::home_dir() {
                    let p = home.join(".claude/plugins/known_marketplaces.json");
                    if p.is_file()
                        && let Ok(text) = std::fs::read_to_string(&p)
                        && let Ok(parsed) = serde_json::from_str::<Value>(&text)
                    {
                        val = parsed;
                    }
                }
                if *json {
                    let _ = out_ln!("{}", serde_json::to_string_pretty(&val)?);
                } else if val.as_object().is_some_and(|m| m.is_empty()) {
                    let _ = out_ln!("No marketplaces configured.");
                } else {
                    let _ = out_ln!("{}", serde_json::to_string_pretty(&val)?);
                }
                Ok(())
            }
            MarketplaceCommands::Add { source, .. } => {
                println!(
                    "Plugin marketplace management is not yet implemented in Kraut Code (source: {source})."
                );
                Ok(())
            }
            MarketplaceCommands::Remove { name, .. } => {
                println!(
                    "Plugin marketplace management is not yet implemented in Kraut Code (name: {name})."
                );
                Ok(())
            }
            MarketplaceCommands::Update { .. } => {
                println!("Plugin marketplace updates are not yet implemented in Kraut Code.");
                Ok(())
            }
        },
        _ => {
            println!(
                "This `plugin` subcommand is not yet implemented in Kraut Code. Try `kraut plugin list` or `kraut plugin validate <path>`."
            );
            Ok(())
        }
    }
}

fn cmd_providers(
    cwd: &Path,
    settings: &Settings,
    category_filter: Option<&str>,
    as_json: bool,
) -> anyhow::Result<()> {
    let filter_cat = match category_filter {
        Some(s) => Some(
            s.parse::<kraut_config::ProviderCategory>()
                .map_err(anyhow::Error::msg)?,
        ),
        None => None,
    };

    let registry = kraut_core::ProviderRegistry::new(cwd, settings.clone());
    let providers = registry.list_providers();
    let entries: Vec<_> = providers
        .into_iter()
        .filter(|p| {
            let meta = kraut_config::provider_meta(&p.id);
            filter_cat.is_none_or(|c| meta.category == c)
        })
        .collect();

    if as_json {
        let items: Vec<Value> = entries
            .iter()
            .map(|p| {
                let meta = kraut_config::provider_meta(&p.id);
                let desc = kraut_config::builtin_provider(&p.id);
                let custom = registry.providers_file().get(&p.id);
                let auth_src = kraut_config::describe_auth_source(desc, custom, settings);
                json!({
                    "id": p.id,
                    "name": p.display_name,
                    "category": meta.category.as_str(),
                    "privacy": meta.privacy,
                    "aliases": meta.aliases,
                    "docsUrl": meta.docs_url,
                    "notes": meta.notes,
                    "configured": p.configured,
                    "authSource": auth_src,
                    "custom": p.is_custom,
                    "envVars": p.env_vars,
                    "baseUrl": p.base_url,
                    "sampleModels": p.models,
                })
            })
            .collect();
        let _ = out_ln!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }

    if !out_ln!(
        "Kraut Code Providers  (use `--model <prefix>:<model>` or `kraut providers info <id>`)\n"
    ) {
        return Ok(());
    }
    for cat in [
        kraut_config::ProviderCategory::Frontier,
        kraut_config::ProviderCategory::Local,
        kraut_config::ProviderCategory::Private,
        kraut_config::ProviderCategory::Cloud,
    ] {
        if filter_cat.is_some_and(|c| c != cat) {
            continue;
        }
        let group: Vec<_> = entries
            .iter()
            .filter(|p| kraut_config::provider_meta(&p.id).category == cat)
            .collect();
        if group.is_empty() {
            continue;
        }
        if !out_ln!("{} ({})", cat.heading(), cat.as_str()) {
            return Ok(());
        }
        for p in group {
            let meta = kraut_config::provider_meta(&p.id);
            let desc = kraut_config::builtin_provider(&p.id);
            let custom = registry.providers_file().get(&p.id);
            let auth_src = kraut_config::describe_auth_source(desc, custom, settings);
            let mark = if p.configured { "✓" } else { "·" };
            let status = match auth_src.as_deref() {
                Some(src) => format!("[{src}]"),
                None if !p.env_vars.is_empty() => format!("(set {})", p.env_vars[0]),
                None => "(unconfigured)".to_string(),
            };
            let prefix = meta.aliases.first().copied().unwrap_or(&p.id);
            if !out_ln!(
                "  {mark} {:<12} {:<22} {:<18} {}",
                format!("{prefix}:"),
                p.display_name,
                meta.privacy,
                status
            ) {
                return Ok(());
            }
        }
        if !out_ln!() {
            return Ok(());
        }
    }
    if !out_ln!("Tips:")
        || !out_ln!("  • Details & examples:  kraut providers info venice")
        || !out_ln!("  • Store key securely:  kraut auth login --provider <id> --key <KEY>")
        || !out_ln!("  • Filter private/EU:   kraut providers --category private")
    {
        return Ok(());
    }
    let _ = out_ln!(
        "  • Custom endpoints:    ~/.kraut/providers.json  or  ~/.config/opencode/opencode.json"
    );
    Ok(())
}

fn cmd_provider_info(
    cwd: &Path,
    settings: &Settings,
    raw_id: &str,
    as_json: bool,
) -> anyhow::Result<()> {
    let canonical = kraut_config::canonical_provider_id(raw_id);
    let registry = kraut_core::ProviderRegistry::new(cwd, settings.clone());
    let Some(p) = registry
        .list_providers()
        .into_iter()
        .find(|x| x.id == canonical)
    else {
        anyhow::bail!(
            "Unknown provider '{raw_id}'. Run `kraut providers` to list all supported providers."
        );
    };
    let meta = kraut_config::provider_meta(&p.id);
    let desc = kraut_config::builtin_provider(&p.id);
    let custom = registry.providers_file().get(&p.id);
    let auth_src = kraut_config::describe_auth_source(desc, custom, settings);
    let prefix = meta.aliases.first().copied().unwrap_or(&p.id);

    if as_json {
        let _ = out_ln!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "id": p.id,
                "name": p.display_name,
                "category": meta.category.as_str(),
                "privacy": meta.privacy,
                "aliases": meta.aliases,
                "baseUrl": p.base_url,
                "docsUrl": meta.docs_url,
                "notes": meta.notes,
                "configured": p.configured,
                "authSource": auth_src,
                "envVars": p.env_vars,
                "models": p.models,
            }))?
        );
        return Ok(());
    }

    if !out_ln!("{} ({})", p.display_name, p.id)
        || !out_ln!("  Category:   {}", meta.category.heading())
        || !out_ln!("  Privacy:    {}", meta.privacy)
        || !out_ln!("  Endpoint:   {}", p.base_url)
    {
        return Ok(());
    }
    if !meta.aliases.is_empty()
        && !out_ln!(
            "  Prefixes:   {}",
            meta.aliases
                .iter()
                .map(|a| format!("{a}:<model>"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    {
        return Ok(());
    }
    if !out_ln!(
        "  Auth:       {}",
        auth_src.as_deref().unwrap_or("not configured")
    ) || !out_ln!("  Docs/Keys:  {}", meta.docs_url)
        || !out_ln!("  Notes:      {}\n", meta.notes)
    {
        return Ok(());
    }

    if p.needs_api_key && !p.env_vars.is_empty() {
        let env_var = &p.env_vars[0];
        if !out_ln!("Setup:")
            || !out_ln!(
                "  kraut auth login --provider {} --key \"${env_var}\"   # OS keyring (recommended)",
                p.id
            )
            || !out_ln!("  export {env_var}=\"<your-key>\"")
            || !out_ln!()
        {
            return Ok(());
        }
    } else if p.id == "huggingface"
        && (!out_ln!("Setup:")
            || !out_ln!(
                "  kraut engine diag                    # Inspect Apple Silicon / CUDA / RAM"
            )
            || !out_ln!(
                "  kraut engine install                 # Install uv + venv + MLX / PyTorch"
            )
            || !out_ln!())
    {
        return Ok(());
    }

    if !out_ln!("Examples:") {
        return Ok(());
    }
    for m in p.models.iter().take(4) {
        let extra = if p.id == "huggingface" {
            " --auto-install"
        } else {
            ""
        };
        let pricing = kraut_core::lookup_pricing(&p.id, m);
        if !out_ln!(
            "  kraut --model {prefix}:{m}{extra}   ({})",
            pricing.format_short()
        ) {
            return Ok(());
        }
    }
    Ok(())
}

fn cmd_models(
    cwd: &Path,
    settings: &Settings,
    provider_filter: Option<&str>,
    as_json: bool,
) -> anyhow::Result<()> {
    let registry = kraut_core::ProviderRegistry::new(cwd, settings.clone());
    let filter = provider_filter.map(kraut_config::canonical_provider_id);
    let mut items: Vec<Value> = Vec::new();
    for p in registry.list_providers() {
        if let Some(ref f) = filter
            && p.id != *f
        {
            continue;
        }
        let meta = kraut_config::provider_meta(&p.id);
        let prefix = meta.aliases.first().copied().unwrap_or(&p.id);
        for m in p.models {
            let pricing = kraut_core::lookup_pricing_cached(&p.id, &m);
            let prof = kraut_core::profile_for_model(&p.id, &m);
            items.push(json!({
                "provider": p.id,
                "id": format!("{prefix}:{m}"),
                "model": m,
                "configured": p.configured,
                "inputPerM": pricing.input_per_m,
                "outputPerM": pricing.output_per_m,
                "cacheReadPerM": pricing.cache_read_per_m,
                "contextWindow": pricing.context_window,
                "estimatedPrice": pricing.estimated,
                "family": prof.family,
                "harnessNote": prof.note,
            }));
        }
    }

    if as_json {
        let _ = out_ln!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }
    if items.is_empty() {
        let _ = out_ln!(
            "No models listed for provider '{}'.",
            provider_filter.unwrap_or("")
        );
        return Ok(());
    }
    if !out_ln!("  {:<46} {:<24} HARNESS", "MODEL", "PRICE (in/out per 1M)") {
        return Ok(());
    }
    for item in items {
        let id = item["id"].as_str().unwrap_or("");
        let ok = if item["configured"].as_bool().unwrap_or(false) {
            "●"
        } else {
            "○"
        };
        let p_in = item["inputPerM"].as_f64().unwrap_or(0.0);
        let p_out = item["outputPerM"].as_f64().unwrap_or(0.0);
        let ctx_k = item["contextWindow"].as_u64().unwrap_or(0) / 1_000;
        let est = if item["estimatedPrice"].as_bool().unwrap_or(false) {
            "~"
        } else {
            ""
        };
        let price = if p_in == 0.0 && p_out == 0.0 {
            format!("free (local) · {ctx_k}k")
        } else {
            format!("{est}${p_in:.2}/${p_out:.2} · {ctx_k}k")
        };
        let fam = item["family"].as_str().unwrap_or("generic");
        if !out_ln!("  {ok} {id:<44} {price:<24} {fam}") {
            return Ok(());
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_backup(
    repo: &str,
    host_arg: &str,
    source_filter: Option<&str>,
    id_prefix: Option<&str>,
    min_size_mb: Option<u64>,
    pick: bool,
    delete_local: bool,
    dry_run: bool,
    as_json: bool,
) -> anyhow::Result<()> {
    let hosts = kraut_core::detect_git_hosts();
    let chosen = match host_arg.trim().to_ascii_lowercase().as_str() {
        "github" | "gh" => hosts.iter().find(|h| h.host == kraut_core::GitHost::GitHub),
        "gitlab" | "glab" => hosts.iter().find(|h| h.host == kraut_core::GitHost::GitLab),
        _ => hosts.first(),
    };
    let Some(git_host) = chosen else {
        anyhow::bail!(
            "No authenticated `gh` (GitHub) or `glab` (GitLab) CLI found. \
             Run `gh auth login` or `glab auth login` first."
        );
    };

    let mut sessions = filter_sessions(source_filter, id_prefix, min_size_mb);
    if sessions.is_empty() {
        anyhow::bail!("No matching sessions found to back up.");
    }
    if pick {
        sessions = interactive_pick_sessions(&sessions, "back up")?;
        if sessions.is_empty() {
            println!("No sessions selected — aborted.");
            return Ok(());
        }
    } else if delete_local
        && !dry_run
        && source_filter.is_none()
        && id_prefix.is_none()
        && min_size_mb.is_none()
    {
        use std::io::Write;
        let total_bytes: u64 = sessions.iter().map(|s| s.size_bytes).sum();
        print!(
            "About to back up and DELETE ALL {} session(s) ({}) across all sources after verifying remote push. Continue? [y/N]: ",
            sessions.len(),
            kraut_core::format_bytes(total_bytes)
        );
        std::io::stdout().flush()?;
        let mut confirm = String::new();
        std::io::stdin().read_line(&mut confirm)?;
        if !matches!(confirm.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Aborted — nothing pushed or deleted.");
            return Ok(());
        }
    }

    let report =
        kraut_core::backup_sessions_to_git(git_host.host, repo, &sessions, delete_local, dry_run)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        let prefix = if dry_run { "[dry-run] " } else { "" };
        println!(
            "{prefix}Git backup via {} -> private repo '{}'",
            report.host, report.repo
        );
        println!(
            "  Sessions pushed:         {}\n  Images extracted/dedup:  {} unique / {} deduped\n  Deleted locally:         {} ({} freed)",
            report.sessions_pushed,
            report.unique_images_extracted,
            report.duplicate_images_deduped,
            report.sessions_deleted_locally,
            kraut_core::format_bytes(report.bytes_freed)
        );
        for (sid, err) in &report.failed_sessions {
            eprintln!("  ✗ {sid}: {err}");
        }
    }
    Ok(())
}

fn filter_sessions(
    source_filter: Option<&str>,
    id_prefix: Option<&str>,
    min_size_mb: Option<u64>,
) -> Vec<kraut_core::UnifiedSession> {
    let mut sessions = kraut_core::scan_all_sessions();
    if let Some(src) = source_filter {
        let needle = src.trim().to_ascii_lowercase();
        sessions.retain(|s| {
            s.source.slug() == needle || s.source.label().to_ascii_lowercase().contains(&needle)
        });
    }
    if let Some(pref) = id_prefix {
        sessions.retain(|s| s.id.starts_with(pref));
    }
    if let Some(mb) = min_size_mb {
        let min_bytes = mb.saturating_mul(1024 * 1024);
        sessions.retain(|s| s.size_bytes >= min_bytes);
    }
    sessions.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    sessions
}

fn print_sessions_table(
    sessions: &[kraut_core::UnifiedSession],
    total_bytes: u64,
    limit: Option<usize>,
) -> anyhow::Result<bool> {
    let show = limit.unwrap_or(sessions.len()).min(sessions.len());
    if !out_ln!(
        "  {:>4}  {:>10}  {:>5}  {:<12}  {:<12}  {:>5}  {:<10}  TITLE",
        "#",
        "SIZE",
        "SHARE",
        "ID",
        "SOURCE",
        "FILES",
        "UPDATED"
    ) {
        return Ok(false);
    }
    for (i, s) in sessions.iter().take(show).enumerate() {
        let pct = if total_bytes == 0 {
            0.0
        } else {
            (s.size_bytes as f64 / total_bytes as f64) * 100.0
        };
        if !out_ln!(
            "  {:>4}  {:>10}  {:>4.1}%  {:<12}  {:<12}  {:>5}  {:<10}  {}",
            i + 1,
            kraut_core::format_bytes(s.size_bytes),
            pct,
            s.id.chars().take(12).collect::<String>(),
            s.source.slug(),
            s.file_count,
            s.modified.format("%Y-%m-%d"),
            s.title.chars().take(48).collect::<String>()
        ) {
            return Ok(false);
        }
    }
    if show < sessions.len()
        && !out_ln!(
            "  ... and {} more (omit --limit to show all)",
            sessions.len() - show
        )
    {
        return Ok(false);
    }
    Ok(true)
}

fn parse_selection(
    spec: &str,
    sessions: &[kraut_core::UnifiedSession],
) -> anyhow::Result<Vec<usize>> {
    let trimmed = spec.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "q" || trimmed == "none" {
        return Ok(Vec::new());
    }
    if trimmed == "all" || trimmed == "*" {
        return Ok((0..sessions.len()).collect());
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        let mb: u64 = rest
            .trim()
            .trim_end_matches("mb")
            .trim_end_matches('m')
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid size filter '{spec}' (expected e.g. >100mb)"))?;
        let min_bytes = mb.saturating_mul(1024 * 1024);
        return Ok(sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.size_bytes >= min_bytes)
            .map(|(i, _)| i)
            .collect());
    }
    let mut picked = std::collections::BTreeSet::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            let start: usize = a
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid range '{p}'"))?;
            let end: usize = b
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid range '{p}'"))?;
            if start == 0 || end == 0 || start > end || end > sessions.len() {
                anyhow::bail!("Range '{p}' out of bounds (1..={})", sessions.len());
            }
            for idx in start..=end {
                picked.insert(idx - 1);
            }
        } else {
            let n: usize = p
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid index '{p}'"))?;
            if n == 0 || n > sessions.len() {
                anyhow::bail!("Index {n} out of bounds (1..={})", sessions.len());
            }
            picked.insert(n - 1);
        }
    }
    Ok(picked.into_iter().collect())
}

fn interactive_pick_sessions(
    sessions: &[kraut_core::UnifiedSession],
    verb: &str,
) -> anyhow::Result<Vec<kraut_core::UnifiedSession>> {
    use std::io::Write;
    let total_bytes: u64 = sessions.iter().map(|s| s.size_bytes).sum();
    println!(
        "Select sessions to {verb} ({} total, {}):",
        sessions.len(),
        kraut_core::format_bytes(total_bytes)
    );
    if !print_sessions_table(sessions, total_bytes, None)? {
        return Ok(Vec::new());
    }
    print!("\nPick rows (e.g. 1,3,5-8 | >100mb | all | empty to cancel): ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let idxs = parse_selection(&line, sessions)?;
    if idxs.is_empty() {
        return Ok(Vec::new());
    }
    let chosen: Vec<_> = idxs.into_iter().map(|i| sessions[i].clone()).collect();
    let sum: u64 = chosen.iter().map(|s| s.size_bytes).sum();
    print!(
        "Selected {} session(s) totaling {}. Proceed? [y/N]: ",
        chosen.len(),
        kraut_core::format_bytes(sum)
    );
    std::io::stdout().flush()?;
    let mut confirm = String::new();
    std::io::stdin().read_line(&mut confirm)?;
    if matches!(confirm.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(chosen)
    } else {
        Ok(Vec::new())
    }
}

#[allow(clippy::too_many_arguments)]
async fn cmd_archive(
    list_only: bool,
    source_filter: Option<&str>,
    id_prefix: Option<&str>,
    min_size_mb: Option<u64>,
    limit: Option<usize>,
    pick: bool,
    out_path: Option<&Path>,
    extract_images: bool,
    as_json: bool,
    upload_azlin: bool,
    azlin_bucket: Option<&str>,
    azlin_region: &str,
) -> anyhow::Result<()> {
    let mut sessions = filter_sessions(source_filter, id_prefix, min_size_mb);
    let ov = kraut_core::compute_disk_overview(&sessions);

    if list_only {
        if as_json {
            let _ = out_ln!(
                "{}",
                serde_json::to_string_pretty(&json!({ "overview": ov, "sessions": sessions }))?
            );
            return Ok(());
        }
        if !out_ln!(
            "Total: {} session(s), {}",
            ov.total_sessions,
            kraut_core::format_bytes(ov.total_bytes)
        ) {
            return Ok(());
        }
        for (src, (count, bytes)) in &ov.by_source {
            if !out_ln!(
                "  {src:<16} {:>10}  ({count})",
                kraut_core::format_bytes(*bytes)
            ) {
                return Ok(());
            }
        }
        if !out_ln!("\nSessions sorted by size (largest first):")
            || !print_sessions_table(&sessions, ov.total_bytes, limit)?
            || !out_ln!("\nSelect which chats to archive or back up:")
            || !out_ln!(
                "  kraut archive --pick                          Interactive multi-select (.zip)"
            )
            || !out_ln!(
                "  kraut archive --min-size 100                  Archive only chats >= 100 MiB"
            )
            || !out_ln!("  kraut archive --source claude --id <id>       Archive one specific chat")
        {
            return Ok(());
        }
        let _ = out_ln!(
            "  kraut backup --pick --dry-run                 Pick chats for private GitHub backup"
        );
        return Ok(());
    }

    if sessions.is_empty() {
        anyhow::bail!("No matching sessions found to archive.");
    }
    if pick {
        sessions = interactive_pick_sessions(&sessions, "archive")?;
        if sessions.is_empty() {
            println!("No sessions selected — aborted.");
            return Ok(());
        }
    }
    let dest = match out_path {
        Some(p) => p.to_path_buf(),
        None => kraut_core::default_archive_dir().join(format!(
            "kraut-backup-{}.zip",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        )),
    };
    let report = kraut_core::archive_sessions_with_report(&sessions, &dest, extract_images)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "Archived {} session(s): {} -> {} ({})",
            report.sessions_archived,
            kraut_core::format_bytes(report.raw_bytes),
            report.zip_path.display(),
            kraut_core::format_bytes(report.zip_bytes)
        );
        println!(
            "Images extracted: {} unique, {} deduplicated ({} saved from base64/dup overhead)",
            report.unique_images_extracted,
            report.duplicate_images_deduped,
            kraut_core::format_bytes(report.base64_bytes_saved)
        );
    }
    if upload_azlin {
        let session = kraut_core::load_azlin_session().map_err(anyhow::Error::msg)?;
        let endpoint = kraut_core::resolve_azlin_s3_endpoint()
            .ok_or_else(|| anyhow::anyhow!("No Azlin S3 endpoint configured (set AZLIN_S3_ENDPOINT or ~/.azlin/config.json endpoints.s3)"))?;
        let bucket = azlin_bucket
            .map(str::to_string)
            .or_else(kraut_core::resolve_azlin_bucket)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "No Azlin S3 bucket configured (pass --azlin-bucket or set AZLIN_S3_BUCKET)"
                )
            })?;
        let url = kraut_core::upload_archive_to_azlin_drive(
            &report.zip_path,
            &bucket,
            "kraut-archives",
            &endpoint,
            azlin_region,
            &session,
        )
        .await
        .map_err(anyhow::Error::msg)?;
        if !as_json {
            println!("Uploaded to Azlin Drive (azlin-cloud-kit + SigV4): {url}");
        }
    }
    Ok(())
}

async fn cmd_engine(cmd: &EngineCommands) -> anyhow::Result<()> {
    match cmd {
        EngineCommands::Diag => {
            let hw = kraut_core::detect_hardware();
            println!("{}", kraut_core::format_diagnostics(&hw));
            Ok(())
        }
        EngineCommands::Status => {
            let hw = kraut_core::detect_hardware();
            println!("{}", kraut_core::format_diagnostics(&hw));
            let local_models = kraut_core::discover_local_models();
            if !local_models.is_empty() {
                println!("Discovered local models ({}):", local_models.len());
                for m in local_models.iter().take(12) {
                    println!(
                        "  • [{}] {} ({}) -> {}",
                        m.source,
                        m.id,
                        m.kind,
                        m.path.display()
                    );
                }
            }
            match kraut_core::server_status() {
                Some(s) => {
                    println!(
                        "Managed server: ✓ running ({}, model={}, endpoint={}, pid={})",
                        s.backend, s.model, s.base_url, s.pid
                    );
                    println!("Log: {}", s.log_path.display());
                }
                None => println!("Managed server: · not running"),
            }
            Ok(())
        }
        EngineCommands::Install => {
            let venv = kraut_core::install_local_runtime(print_engine_progress).await?;
            println!("Local runtime ready at {}", venv.display());
            Ok(())
        }
        EngineCommands::Start {
            model,
            auto_install,
        } => {
            let stripped = model
                .strip_prefix("hf:")
                .or_else(|| model.strip_prefix("huggingface:"))
                .unwrap_or(model);
            let state =
                kraut_core::ensure_hf_server(stripped, *auto_install, print_engine_progress)
                    .await?;
            println!(
                "Ready: {} serving {} at {} (pid {})",
                state.backend, state.model, state.base_url, state.pid
            );
            Ok(())
        }
        EngineCommands::Stop => {
            if kraut_core::stop_server()? {
                println!("Stopped local inference server.");
            } else {
                println!("No managed local inference server was running.");
            }
            Ok(())
        }
    }
}

fn print_engine_progress(ev: kraut_core::EngineProgress) {
    match ev {
        kraut_core::EngineProgress::Step { title } => println!("[STEP] {title}"),
        kraut_core::EngineProgress::Diag { message } => println!("[DIAG] {message}"),
        kraut_core::EngineProgress::Log { line } => println!("  {line}"),
        kraut_core::EngineProgress::Ready { state } => {
            println!(
                "[READY] {} ({}) -> {}",
                state.backend, state.model, state.base_url
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn cmd_update(
    check_only: bool,
    rollback: bool,
    pinned_version: Option<&str>,
    allow_unsigned: bool,
    no_gui: bool,
    verify_manifest: Option<&[PathBuf]>,
    app: &str,
    platform_override: Option<&str>,
) -> anyhow::Result<()> {
    use std::cmp::Ordering;

    // 1. Verifier mode invoked by scripts/sign-release.sh self-check.
    if let Some(args) = verify_manifest {
        let (Some(manifest_path), Some(artifact_path), Some(root_pub)) =
            (args.first(), args.get(1), args.get(2))
        else {
            anyhow::bail!("--verify-manifest requires <MANIFEST> <ARTIFACT> <ROOT_PUB>");
        };
        let plat = platform_override.unwrap_or(kraut_core::current_platform());
        match kraut_core::verify_manifest_file(
            manifest_path,
            artifact_path,
            &root_pub.to_string_lossy(),
            app,
            plat,
        ) {
            Ok(sha) => {
                println!("OK: verified signed release manifest (sha256:{sha})");
                return Ok(());
            }
            Err(e) => anyhow::bail!("Manifest verification failed: {e}"),
        }
    }

    // 2. Rollback mode restoring <exe>.prev.
    if rollback {
        let exe = std::env::current_exe()?;
        let kind = kraut_core::InstallKind::detect();
        if !kind.can_self_update() {
            anyhow::bail!("Rollback refused: {}", kind.description());
        }
        kraut_core::rollback_binary(&exe)?;
        println!("Rolled back {} to previous binary.", exe.display());
        return Ok(());
    }

    let current = env!("CARGO_PKG_VERSION");
    let kind = kraut_core::InstallKind::detect();
    println!("Current version: v{current} ({})", kind.description());

    // 3. Check GitHub Releases (latest or pinned tag).
    let res =
        kraut_core::check_latest_release(kraut_core::UPDATE_DEFAULT_REPO, current, pinned_version)
            .await?;

    let state_path = kraut_core::UpdateState::default_path();
    let mut state = kraut_core::UpdateState::load(&state_path);
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    state.last_check_unix = now;
    state.latest_known_version = res.latest_version.clone();
    let _ = state.save(&state_path);

    if pinned_version.is_none() && !res.update_available {
        println!("Already up to date ({}).", res.latest_version);
        return Ok(());
    }
    println!(
        "Available version: {}  ({})",
        res.latest_version, res.release_url
    );
    if check_only {
        return Ok(());
    }

    if !kind.can_self_update() {
        anyhow::bail!(
            "Self-update refused: {}.\nDownload manually from {}",
            kind.description(),
            res.release_url
        );
    }

    let Some(triple) = kraut_core::current_target_triple() else {
        anyhow::bail!(
            "No prebuilt release asset for platform '{}'.",
            kraut_core::current_platform()
        );
    };
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let gui_name = format!("kraut-with-gui-{triple}.{ext}");
    let cli_name = format!("kraut-{triple}.{ext}");
    let asset_name = if !no_gui && res.asset_names.iter().any(|n| n == &gui_name) {
        gui_name
    } else if res.asset_names.iter().any(|n| n == &cli_name) {
        cli_name
    } else {
        anyhow::bail!(
            "Release {} does not include {cli_name}.",
            res.latest_version
        );
    };

    if !kraut_core::safe_version(&res.latest_version) {
        anyhow::bail!("Refusing unsafe version string '{}'.", res.latest_version);
    }
    if !state.highest_version.is_empty()
        && pinned_version.is_none()
        && kraut_core::compare_versions(&res.latest_version, &state.highest_version)
            == Ordering::Less
    {
        anyhow::bail!(
            "Rollback refused: {} < highest verified {}",
            res.latest_version,
            state.highest_version
        );
    }

    let base_url = format!(
        "https://github.com/{}/releases/download/{}",
        kraut_core::UPDATE_DEFAULT_REPO,
        res.latest_version
    );
    let stage_dir = kraut_core::staging_dir();
    let archive_path = stage_dir.join(format!("kraut-{}-{asset_name}", res.latest_version));
    let staged_bin = stage_dir.join(format!(
        "kraut-{}{}",
        res.latest_version,
        if cfg!(windows) { ".exe" } else { "" }
    ));

    println!("Downloading {asset_name}...");
    kraut_core::download_to_file(&format!("{base_url}/{asset_name}"), &archive_path).await?;

    // 4. Verify signature chain: prefer post-quantum azlin-crypto Suite 4 -> Suite 3 chain!
    if !kraut_core::PQC_ROOT_PUBLIC_KEYS.is_empty() {
        let sig_opt =
            kraut_core::fetch_text_optional(&format!("{base_url}/{asset_name}.pqc.sig")).await;
        let ks_opt =
            kraut_core::fetch_text_optional(&format!("{base_url}/pqc-signing-key-statement.txt"))
                .await;
        let ks_sig_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/pqc-signing-key-statement.pqc.sig"
        ))
        .await;
        let rs_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/{asset_name}.pqc-release-statement.txt"
        ))
        .await;
        let rs_sig_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/{asset_name}.pqc-release-statement.pqc.sig"
        ))
        .await;

        let (Some(sig_b64), Some(ks), Some(ks_sig_b64), Some(rs), Some(rs_sig_b64)) =
            (sig_opt, ks_opt, ks_sig_opt, rs_opt, rs_sig_opt)
        else {
            let _ = std::fs::remove_file(&archive_path);
            anyhow::bail!(
                "Release {} is missing PQC signature sidecars — refusing unsigned update.",
                res.latest_version
            );
        };
        let pqc_info = kraut_core::PqcSignedReleaseInfo {
            version: res.latest_version.trim_start_matches('v').to_string(),
            download_url: format!("{base_url}/{asset_name}"),
            signature_b64: sig_b64,
            signing_key_statement: ks,
            signing_key_statement_sig_b64: ks_sig_b64,
            release_statement: rs,
            release_statement_sig_b64: rs_sig_b64,
            ..Default::default()
        };
        let expect = kraut_core::VerifyExpect {
            app: kraut_core::UPDATE_APP_ID.to_string(),
            platform: kraut_core::current_platform().to_string(),
        };
        let sha = kraut_core::verify_pqc_release_chain(
            &archive_path,
            &pqc_info,
            kraut_core::PQC_ROOT_PUBLIC_KEYS,
            &expect,
            &mut state,
            now,
        )
        .map_err(|e| {
            let _ = std::fs::remove_file(&archive_path);
            anyhow::anyhow!("PQC signature verification FAILED (discarded download): {e}")
        })?;
        println!(
            "Verified PQC Suite 4 -> Suite 3 release chain (Ed25519 + ML-DSA-87 + SLH-DSA, sha384:{sha})."
        );
    } else if !kraut_core::ROOT_PUBLIC_KEYS.is_empty() {
        let sig_opt =
            kraut_core::fetch_text_optional(&format!("{base_url}/{asset_name}.minisig")).await;
        let ks_opt =
            kraut_core::fetch_text_optional(&format!("{base_url}/signing-key-statement.txt")).await;
        let ks_sig_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/signing-key-statement.txt.minisig"
        ))
        .await;
        let rs_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/{asset_name}.release-statement.txt"
        ))
        .await;
        let rs_sig_opt = kraut_core::fetch_text_optional(&format!(
            "{base_url}/{asset_name}.release-statement.txt.minisig"
        ))
        .await;

        let (Some(sig), Some(ks), Some(ks_sig), Some(rs), Some(rs_sig)) =
            (sig_opt, ks_opt, ks_sig_opt, rs_opt, rs_sig_opt)
        else {
            let _ = std::fs::remove_file(&archive_path);
            anyhow::bail!(
                "Release {} is missing minisign signature sidecars — refusing unsigned update.",
                res.latest_version
            );
        };
        let release_info = kraut_core::SignedReleaseInfo {
            version: res.latest_version.trim_start_matches('v').to_string(),
            download_url: format!("{base_url}/{asset_name}"),
            signature: sig,
            signing_key_statement: ks,
            signing_key_statement_sig: ks_sig,
            release_statement: rs,
            release_statement_sig: rs_sig,
            ..Default::default()
        };
        let expect = kraut_core::VerifyExpect {
            app: kraut_core::UPDATE_APP_ID.to_string(),
            platform: kraut_core::current_platform().to_string(),
        };
        let sha = kraut_core::verify_release_chain(
            &archive_path,
            &release_info,
            kraut_core::ROOT_PUBLIC_KEYS,
            &expect,
            &mut state,
            now,
        )
        .map_err(|e| {
            let _ = std::fs::remove_file(&archive_path);
            anyhow::anyhow!("Signature verification FAILED (discarded download): {e}")
        })?;
        println!("Verified minisign release chain (sha256:{sha}).");
    } else {
        // Pre-ceremony: no root key compiled in yet. Verify SHA-384 (matching tools.azlin.io / azci)
        // or fall back to SHA-256 sidecar, and refuse silent unsigned install without --allow-unsigned.
        let sha384_url = format!("{base_url}/{asset_name}.sha384");
        let sha256_url = format!("{base_url}/{asset_name}.sha256");
        if let Some(sha_text) = kraut_core::fetch_text_optional(&sha384_url).await {
            let sha = kraut_core::verify_sha384_pin(&archive_path, &sha_text).map_err(|e| {
                let _ = std::fs::remove_file(&archive_path);
                anyhow::anyhow!("SHA-384 verification FAILED: {e}")
            })?;
            println!("Verified SHA-384 sidecar (sha384:{sha}).");
        } else if let Some(sha_text) = kraut_core::fetch_text_optional(&sha256_url).await {
            let sha = kraut_core::verify_sha256_pin(&archive_path, &sha_text).map_err(|e| {
                let _ = std::fs::remove_file(&archive_path);
                anyhow::anyhow!("Checksum verification FAILED: {e}")
            })?;
            println!("Verified SHA-256 sidecar (sha256:{sha}).");
        }
        if !allow_unsigned {
            let _ = std::fs::remove_file(&archive_path);
            anyhow::bail!(
                "No compiled-in PQC or legacy root signing key is pinned yet.\n\
                 Re-run with `kraut update --allow-unsigned` to install using SHA-256 only,\n\
                 or run `kraut sign setup` and pin PQC_ROOT_PUBLIC_KEYS in crates/kraut-core/src/pqc_signing.rs."
            );
        }
        eprintln!(
            "WARNING: installing {} without PQC signature chain (--allow-unsigned).",
            res.latest_version
        );
    }

    kraut_core::extract_kraut_binary(&archive_path, &staged_bin)?;
    let exe = std::env::current_exe()?;
    let backup = kraut_core::atomic_swap_binary(&staged_bin, &exe)?;
    let _ = std::fs::remove_file(&archive_path);
    let _ = std::fs::remove_file(&staged_bin);

    state.last_applied_version = res.latest_version.clone();
    let _ = state.save(&state_path);
    println!(
        "Updated {} to {} (backup kept at {} for `kraut update --rollback`).",
        exe.display(),
        res.latest_version,
        backup.display()
    );
    Ok(())
}

fn format_doc_for_terminal(markdown: &str) -> String {
    use std::io::IsTerminal;
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    if !color {
        return markdown.to_string();
    }
    let mut out = String::new();
    let mut in_code = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&format!("\x1b[38;2;96;168;252m  {line}\x1b[0m\n"));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            out.push_str(&format!("\x1b[1;38;2;235;130;82m{h}\x1b[0m\n"));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            out.push_str(&format!("\n\x1b[1;38;2;92;204;146m{h}\x1b[0m\n"));
        } else if let Some(h) = trimmed.strip_prefix("### ") {
            out.push_str(&format!("\x1b[1;38;2;170;142;250m{h}\x1b[0m\n"));
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            out.push_str(&format!("  \x1b[38;2;92;204;146m•\x1b[0m {item}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn default_pqc_keys_dir() -> PathBuf {
    std::env::var_os("KRAUT_RELEASE_KEYS")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".kraut-release-keys")))
        .unwrap_or_else(|| PathBuf::from(".kraut-release-keys"))
}

fn cmd_sign(cmd: &SignCommands) -> anyhow::Result<()> {
    use azul_crypto::registry::{SUITE_ROOT_1024, SUITE_STRONG_1024};
    use azul_crypto::sig::{SigningKeys, VerifyKeys};

    let now = chrono::Utc::now().timestamp().max(0) as u64;
    match cmd {
        SignCommands::Setup {
            keys,
            generation,
            expires_days,
            force,
        } => {
            let dir = keys.clone().unwrap_or_else(default_pqc_keys_dir);
            std::fs::create_dir_all(&dir)?;
            let root_sec_path = dir.join("root.key");
            let root_pub_path = dir.join("root.pub.hex");
            let sign_sec_path = dir.join("signing.key");
            let sign_pub_path = dir.join("signing.pub.hex");

            if !force && (root_sec_path.exists() || sign_sec_path.exists()) {
                anyhow::bail!(
                    "PQC keys already exist in {} (pass --force to overwrite).",
                    dir.display()
                );
            }

            println!(
                "Generating Suite 4 PQC root key (Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s)..."
            );
            let (root_pub, root_sec) =
                kraut_core::generate_pqc_root_keypair().map_err(|e| anyhow::anyhow!(e))?;
            let root_sec_hex = kraut_core::hex_encode_bytes(&root_sec.to_bytes());
            let root_pub_hex = kraut_core::hex_encode_bytes(&root_pub.to_bytes());

            kraut_core::write_secret_file(&root_sec_path, &root_sec_hex)?;
            std::fs::write(&root_pub_path, &root_pub_hex)?;
            match kraut_config::keyring_store::store_named_secret(
                kraut_core::KEYRING_ROOT_ACCOUNT,
                &root_sec_hex,
            ) {
                Ok(()) => println!(
                    "Stored Suite 4 root key in OS Keychain (account: {}).",
                    kraut_core::KEYRING_ROOT_ACCOUNT
                ),
                Err(e) => eprintln!(
                    "Note: OS Keychain unavailable ({e}); kept key at {}",
                    root_sec_path.display()
                ),
            }

            println!("Generating Suite 3 PQC CI signing key (Ed25519 + ML-DSA-87)...");
            let (sign_pub, sign_sec) =
                kraut_core::generate_pqc_signing_keypair().map_err(|e| anyhow::anyhow!(e))?;
            let sign_sec_hex = kraut_core::hex_encode_bytes(&sign_sec.to_bytes());
            let sign_pub_hex = kraut_core::hex_encode_bytes(&sign_pub.to_bytes());
            kraut_core::write_secret_file(&sign_sec_path, &sign_sec_hex)?;
            std::fs::write(&sign_pub_path, &sign_pub_hex)?;

            let expires = now.saturating_add(expires_days.saturating_mul(86_400));
            let (stmt, stmt_sig) =
                kraut_core::sign_pqc_key_statement(&root_sec, &sign_pub, expires, *generation, now)
                    .map_err(|e| anyhow::anyhow!(e))?;
            let stmt_path = dir.join("pqc-signing-key-statement.txt");
            let stmt_sig_path = dir.join("pqc-signing-key-statement.pqc.sig");
            std::fs::write(&stmt_path, &stmt)?;
            std::fs::write(&stmt_sig_path, &stmt_sig)?;

            println!("\nPQC setup complete in {}", dir.display());
            println!(
                "\n1. Pin this Suite 4 root public key in crates/kraut-core/src/pqc_signing.rs (PQC_ROOT_PUBLIC_KEYS):"
            );
            println!("   {root_pub_hex}");
            println!("\n2. Upload the 5 CI secrets with GitHub CLI:");
            println!(
                "   gh secret set KRAUT_PQC_SIGNING_KEY_HEX       --repo fschutt/kraut-code < \"{}\"",
                sign_sec_path.display()
            );
            println!(
                "   gh secret set KRAUT_PQC_SIGNING_PUB_HEX       --repo fschutt/kraut-code < \"{}\"",
                sign_pub_path.display()
            );
            println!(
                "   gh secret set KRAUT_PQC_ROOT_PUB_HEX          --repo fschutt/kraut-code < \"{}\"",
                root_pub_path.display()
            );
            println!(
                "   gh secret set KRAUT_PQC_KEY_STATEMENT         --repo fschutt/kraut-code < \"{}\"",
                stmt_path.display()
            );
            println!(
                "   gh secret set KRAUT_PQC_KEY_STATEMENT_SIG_B64 --repo fschutt/kraut-code < \"{}\"",
                stmt_sig_path.display()
            );
            println!(
                "\n3. Back up {} offline (never upload root.key to GitHub Actions).",
                root_sec_path.display()
            );
            Ok(())
        }
        SignCommands::Statement {
            keys,
            generation,
            expires_days,
        } => {
            let dir = keys.clone().unwrap_or_else(default_pqc_keys_dir);
            let root_sec_hex =
                kraut_config::keyring_store::get_named_secret(kraut_core::KEYRING_ROOT_ACCOUNT)
                    .or_else(|| std::fs::read_to_string(dir.join("root.key")).ok())
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "No Suite 4 root key found in OS Keychain or {}/root.key.",
                            dir.display()
                        )
                    })?;
            let root_sec_bytes =
                kraut_core::hex_decode_bytes(&root_sec_hex).map_err(|e| anyhow::anyhow!(e))?;
            let root_sec = SigningKeys::from_bytes(SUITE_ROOT_1024, &root_sec_bytes)
                .map_err(|e| anyhow::anyhow!("invalid Suite 4 root key: {e:?}"))?;

            let sign_pub_hex = std::fs::read_to_string(dir.join("signing.pub.hex"))?;
            let sign_pub_bytes =
                kraut_core::hex_decode_bytes(&sign_pub_hex).map_err(|e| anyhow::anyhow!(e))?;
            let sign_pub = VerifyKeys::from_bytes(SUITE_STRONG_1024, &sign_pub_bytes)
                .map_err(|e| anyhow::anyhow!("invalid Suite 3 signing pubkey: {e:?}"))?;

            let expires = now.saturating_add(expires_days.saturating_mul(86_400));
            let (stmt, stmt_sig) =
                kraut_core::sign_pqc_key_statement(&root_sec, &sign_pub, expires, *generation, now)
                    .map_err(|e| anyhow::anyhow!(e))?;
            std::fs::write(dir.join("pqc-signing-key-statement.txt"), &stmt)?;
            std::fs::write(dir.join("pqc-signing-key-statement.pqc.sig"), &stmt_sig)?;
            println!(
                "Signed generation {generation} statement (valid {expires_days} days) in {}",
                dir.display()
            );
            Ok(())
        }
        SignCommands::Release {
            keys,
            artifact,
            version,
            url,
            platform,
            app,
            min_generation,
            sidecars,
            out,
        } => {
            let dir = keys.clone().unwrap_or_else(default_pqc_keys_dir);
            let sign_sec_hex = std::fs::read_to_string(dir.join("signing.key"))?;
            let sign_sec_bytes =
                kraut_core::hex_decode_bytes(&sign_sec_hex).map_err(|e| anyhow::anyhow!(e))?;
            let sign_sec = SigningKeys::from_bytes(SUITE_STRONG_1024, &sign_sec_bytes)
                .map_err(|e| anyhow::anyhow!("invalid Suite 3 signing key: {e:?}"))?;

            let key_stmt = std::fs::read_to_string(dir.join("pqc-signing-key-statement.txt"))?;
            let key_stmt_sig =
                std::fs::read_to_string(dir.join("pqc-signing-key-statement.pqc.sig"))?;
            let root_pub_hex = std::fs::read_to_string(dir.join("root.pub.hex"))?;

            let info = kraut_core::sign_pqc_release_artifact(
                &sign_sec,
                key_stmt.trim(),
                key_stmt_sig.trim(),
                artifact,
                app,
                version,
                platform,
                url,
                *min_generation,
                now,
            )
            .map_err(|e| anyhow::anyhow!(e))?;

            let mut state = kraut_core::UpdateState::default();
            let sha = kraut_core::verify_pqc_release_chain(
                artifact,
                &info,
                &[root_pub_hex.trim()],
                &kraut_core::VerifyExpect {
                    app: app.clone(),
                    platform: platform.clone(),
                },
                &mut state,
                now,
            )
            .map_err(|e| anyhow::anyhow!("self-check failed (refusing to publish): {e}"))?;

            if let Some(sdir) = sidecars {
                std::fs::create_dir_all(sdir)?;
                let base = artifact
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "artifact".into());
                std::fs::write(sdir.join(format!("{base}.pqc.sig")), &info.signature_b64)?;
                std::fs::write(
                    sdir.join("pqc-signing-key-statement.txt"),
                    &info.signing_key_statement,
                )?;
                std::fs::write(
                    sdir.join("pqc-signing-key-statement.pqc.sig"),
                    &info.signing_key_statement_sig_b64,
                )?;
                std::fs::write(
                    sdir.join(format!("{base}.pqc-release-statement.txt")),
                    &info.release_statement,
                )?;
                std::fs::write(
                    sdir.join(format!("{base}.pqc-release-statement.pqc.sig")),
                    &info.release_statement_sig_b64,
                )?;
            }

            let manifest_json =
                serde_json::to_string_pretty(&kraut_core::PqcReleaseManifest { latest: info })?;
            if let Some(out_path) = out {
                std::fs::write(out_path, manifest_json)?;
            } else {
                println!("{manifest_json}");
            }
            println!(
                "Signed & verified PQC Suite 4 -> Suite 3 release for {app} {version} ({platform}, sha384:{sha})."
            );
            Ok(())
        }
        SignCommands::Verify {
            manifest,
            artifact,
            root_pub,
            app,
            platform,
        } => {
            let root_hex = if Path::new(root_pub).is_file() {
                std::fs::read_to_string(root_pub)?
            } else {
                root_pub.clone()
            };
            let plat = platform
                .as_deref()
                .unwrap_or(kraut_core::current_platform());
            let sha = kraut_core::verify_pqc_manifest_file(
                manifest,
                artifact,
                root_hex.trim(),
                app,
                plat,
                now,
            )
            .map_err(|e| anyhow::anyhow!("PQC verification failed: {e}"))?;
            println!(
                "OK: verified PQC Suite 4 -> Suite 3 manifest (Ed25519 + ML-DSA-87 + SLH-DSA, sha384:{sha})"
            );
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_session(id: &str, mb: u64) -> kraut_core::UnifiedSession {
        kraut_core::UnifiedSession {
            id: id.to_string(),
            source: kraut_core::SessionSource::ClaudeCode,
            title: id.to_string(),
            project_hint: "proj".to_string(),
            path: PathBuf::from(format!("/tmp/{id}.jsonl")),
            size_bytes: mb * 1024 * 1024,
            file_count: 1,
            modified: chrono::Utc::now(),
            is_dir: false,
        }
    }

    #[test]
    fn parse_selection_handles_indices_ranges_sizes_all_and_errors() {
        let sessions = vec![
            fake_session("s1", 500),
            fake_session("s2", 150),
            fake_session("s3", 80),
            fake_session("s4", 10),
        ];
        assert_eq!(parse_selection("1,3-4", &sessions).unwrap(), vec![0, 2, 3]);
        assert_eq!(parse_selection(">100mb", &sessions).unwrap(), vec![0, 1]);
        assert_eq!(parse_selection("all", &sessions).unwrap(), vec![0, 1, 2, 3]);
        assert!(parse_selection("", &sessions).unwrap().is_empty());
        assert!(parse_selection("q", &sessions).unwrap().is_empty());
        assert!(parse_selection("5", &sessions).is_err());
        assert!(parse_selection("3-2", &sessions).is_err());
        assert!(parse_selection(">notanumber", &sessions).is_err());
    }
}
