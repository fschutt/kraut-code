use crate::auto_router::select_from_pool;
use crate::checkpoint::CheckpointManager;
use crate::dedup::ReadDedupCache;
use crate::hooks::run_hooks;
use crate::mcp_runtime::McpRuntime;
use crate::model_profile::profile_for_model;
use crate::modes::{
    OutputStyle, ProactivityMode, ThinkingDisplay, ThinkingMode, compact_messages_summary,
    compute_context_breakdown,
};
use crate::permissions::{PermissionDecision, PermissionEngine};
use crate::pricing_cache::lookup_pricing_cached;
use crate::providers::{AnyProvider, StreamDelta, StreamRequest};
use crate::session::SessionStore;
use crate::tag_parser::{
    build_text_tool_instructions, needs_text_tool_prompt, normalize_response_blocks,
};
use crate::tools::{execute_tool, summarize_tool_call, tool_definitions};
use crate::types::{
    AgentEvent, ContentBlock, Message, PermissionRequest, PermissionResponse, Role, Usage,
};
use crate::usage_log::{UsageLog, UsageRecord};
use kraut_config::{EffortLevel, HooksConfig, discover_context_files};
use serde_json::Value;
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub provider_id: String,
    pub model: String,
    pub fallback_models: Vec<String>,
    pub effort: EffortLevel,
    pub thinking_mode: ThinkingMode,
    pub thinking_display: ThinkingDisplay,
    pub max_thinking_tokens: Option<u32>,
    pub task_budget: Option<u32>,
    pub fast_mode: bool,
    pub brief: bool,
    pub proactivity: ProactivityMode,
    pub advisor: Option<String>,
    pub plan_mode_instructions: Option<String>,
    pub output_style: OutputStyle,
    pub cwd: PathBuf,
    pub add_dirs: Vec<PathBuf>,
    pub system_prompt: Option<String>,
    pub append_system_prompt: Option<String>,
    pub append_subagent_system_prompt: Option<String>,
    pub permission_prompt_tool: Option<String>,
    pub exclude_dynamic_system_prompt_sections: bool,
    pub system_prompt_snapshot: bool,
    pub autocompact_tokens: Option<u64>,
    pub include_hook_events: bool,
    pub enabled_tools: Vec<String>,
    pub max_turns: usize,
    pub max_budget_usd: Option<f64>,
    pub bare: bool,
    pub restricted: bool,
    pub betas: Vec<String>,
    pub cache_ttl: Option<String>,
    pub auto_pool: Option<Vec<String>>,
    pub hooks: HooksConfig,
}

pub struct AgentHandle {
    pub session_id: String,
}

pub fn build_system_prompt(cfg: &AgentConfig) -> String {
    if let Some(custom) = &cfg.system_prompt {
        let mut s = custom.clone();
        if let Some(append) = &cfg.append_system_prompt {
            s.push_str("\n\n");
            s.push_str(append);
        }
        return s;
    }

    let style_note = if cfg.brief {
        "Be extremely brief and concise."
    } else {
        match cfg.output_style {
            OutputStyle::Default => "Prefer concise, accurate responses.",
            OutputStyle::Concise => "Be extremely concise and direct. Skip preamble.",
            OutputStyle::Explanatory => "Explain key architectural choices and trade-offs clearly.",
            OutputStyle::Learning => {
                "Teach as you go: explain non-obvious steps and invite the user to verify."
            }
        }
    };

    let mut parts =
        vec!["You are Kraut Code, a fast, helpful software engineering CLI assistant.".to_string()];

    if !cfg.exclude_dynamic_system_prompt_sections {
        parts.push(format!(
            "Environment: cwd={}, os={}, arch={}, provider={}, model={}",
            cfg.cwd.display(),
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg.provider_id,
            cfg.model
        ));
    }

    parts.push(format!(
        "{style_note} Use tools to inspect files before editing them, \
         verify changes when appropriate, and avoid destructive commands without confirmation."
    ));

    match cfg.proactivity {
        ProactivityMode::Ask => {
            parts.push("Ask for confirmation before taking multi-step actions.".to_string());
        }
        ProactivityMode::Proactive => {
            parts.push(
                "Be proactive: inspect, fix, and verify related issues without unnecessary pauses."
                    .to_string(),
            );
        }
        ProactivityMode::Default => {}
    }

    if let Some(ref advisor) = cfg.advisor {
        parts.push(format!("Advisor model configured: {advisor}."));
    }
    if let Some(ref plan_instr) = cfg.plan_mode_instructions {
        parts.push(format!("# Plan Mode Instructions\n{plan_instr}"));
    }
    let profile = profile_for_model(&cfg.provider_id, &cfg.model);
    if !profile.system_prompt_tweaks.is_empty() {
        parts.push(profile.system_prompt_tweaks.to_string());
    }

    if !cfg.bare && !cfg.exclude_dynamic_system_prompt_sections {
        let ctx_files = discover_context_files(&cfg.cwd, &cfg.add_dirs);
        for (path, content) in ctx_files {
            parts.push(format!("# Context from {}\n{}", path.display(), content));
        }
    }

    if let Some(append) = &cfg.append_system_prompt {
        parts.push(append.clone());
    }
    if let Some(sub_append) = &cfg.append_subagent_system_prompt {
        parts.push(format!("# Subagent Instructions\n{sub_append}"));
    }

    parts.join("\n\n")
}

/// Run a multi-turn agent loop for one user prompt, streaming `AgentEvent`s back.
#[allow(clippy::too_many_arguments)]
pub async fn run_agent_turn(
    provider: &AnyProvider,
    cfg: &AgentConfig,
    messages: &mut Vec<Message>,
    permissions: &mut PermissionEngine,
    session: &SessionStore,
    mcp: Option<&McpRuntime>,
    mut checkpoints: Option<&mut CheckpointManager>,
    prompt: String,
    event_tx: mpsc::UnboundedSender<AgentEvent>,
    mut perm_ask: Option<
        impl FnMut(PermissionRequest) -> oneshot::Receiver<PermissionResponse> + Send,
    >,
) -> anyhow::Result<Usage> {
    let checkpoint_id = uuid::Uuid::new_v4().to_string();
    if let Some(cp) = checkpoints.as_deref_mut() {
        cp.begin_turn(&checkpoint_id, &prompt);
    }

    // Auto-strength routing: if `--model ant:auto:opus,sonnet,haiku` was supplied,
    // pick the best model & effort for this prompt (security/review ALWAYS picks strongest!).
    let (routed_model, routed_effort) = if let Some(ref pool) = cfg.auto_pool {
        let decision = select_from_pool(pool, &prompt);
        let (_, mid) =
            kraut_config::parse_model_spec(&decision.chosen_spec, Some(&cfg.provider_id));
        let _ = event_tx.send(AgentEvent::Info {
            message: format!(
                "auto-router: {} -> {} · effort={} ({})",
                decision.complexity, decision.chosen_spec, decision.effort, decision.reason
            ),
        });
        (mid, decision.effort)
    } else {
        (cfg.model.clone(), cfg.effort)
    };

    let final_prompt = if cfg.exclude_dynamic_system_prompt_sections && messages.is_empty() {
        format!(
            "<env cwd=\"{}\" os=\"{}\" arch=\"{}\" provider=\"{}\" model=\"{}\" />\n\n{prompt}",
            cfg.cwd.display(),
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg.provider_id,
            cfg.model
        )
    } else {
        prompt
    };

    let user_msg = Message::user_text(final_prompt);
    let _ = session.append(Some(&cfg.model), &user_msg);
    messages.push(user_msg);

    // Snapshot the rendered system prompt once per session when `--system-prompt-snapshot=on`
    // so mid-session CLAUDE.md edits or env jitter never bust the provider prompt cache.
    let system = load_or_snapshot_system_prompt(cfg, &session.session_id);

    // Optional auto-compaction before hitting context limit.
    if let Some(limit) = cfg.autocompact_tokens {
        let bd = compute_context_breakdown(&system, 0, messages, limit);
        if bd.used_tokens >= (limit.saturating_mul(85) / 100) {
            let (compacted, removed) = compact_messages_summary(messages, 6);
            if removed > 0 {
                *messages = compacted;
                let _ = event_tx.send(AgentEvent::Info {
                    message: format!("Auto-compacted {removed} older message(s) (limit {limit})."),
                });
            }
        }
    }

    let mut tool_defs = tool_definitions(&cfg.enabled_tools);
    if let Some(runtime) = mcp {
        tool_defs.extend(runtime.tool_definitions());
    }
    // Keep tool definitions deterministically ordered by name so prefix/KV caches
    // (Anthropic, OpenAI, DeepSeek, GLM, Venice, vLLM, llama.cpp, MLX) never invalidate.
    tool_defs.sort_by(|a, b| {
        let na = a.get("name").and_then(Value::as_str).unwrap_or("");
        let nb = b.get("name").and_then(Value::as_str).unwrap_or("");
        na.cmp(nb)
    });
    let known_tool_names: Vec<String> = tool_defs
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();

    // For open-weight / local models (hf:gemma, ollama:qwen, etc.), inject concise
    // `<tool_call>` instructions so they work reliably as agentic coders.
    let system = if needs_text_tool_prompt(&cfg.provider_id, &cfg.model) && !tool_defs.is_empty() {
        format!("{system}\n\n{}", build_text_tool_instructions(&tool_defs))
    } else {
        system
    };

    let profile = profile_for_model(&cfg.provider_id, &routed_model);
    let usage_log = UsageLog::new();
    let mut read_dedup = ReadDedupCache::new();
    let mut total_usage = Usage::default();
    let mut active_model = routed_model.clone();
    let thinking_display_str = cfg.thinking_display.to_string();

    for _turn in 0..cfg.max_turns {
        let mut attempt_models = vec![routed_model.clone()];
        attempt_models.extend(cfg.fallback_models.iter().cloned());

        let mut response = None;
        let mut last_err = None;
        for m in &attempt_models {
            active_model = m.clone();
            let req = StreamRequest {
                model: m,
                system: &system,
                messages,
                tools: &tool_defs,
                effort: routed_effort,
                thinking_mode: cfg.thinking_mode,
                thinking_display: Some(thinking_display_str.as_str()),
                thinking_budget_override: cfg.max_thinking_tokens,
                max_tokens: Some(profile.recommended_max_tokens),
                task_budget: cfg.task_budget,
                betas: &cfg.betas,
                fast_mode: cfg.fast_mode,
                cache_ttl: cfg.cache_ttl.as_deref(),
            };
            let tx = event_tx.clone();
            match provider
                .stream_message(&req, move |delta| match delta {
                    StreamDelta::Text(text) => {
                        let _ = tx.send(AgentEvent::TextDelta { text });
                    }
                    StreamDelta::Thinking(text) => {
                        let _ = tx.send(AgentEvent::ThinkingDelta { text });
                    }
                })
                .await
            {
                Ok(resp) => {
                    response = Some(resp);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        let Some(resp) = response else {
            let msg = last_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "API call failed".into());
            let _ = event_tx.send(AgentEvent::Error {
                message: msg.clone(),
            });
            if let Some(cp) = checkpoints.as_deref_mut() {
                cp.finish_turn();
                let _ = cp.save();
            }
            return Err(anyhow::anyhow!(msg));
        };

        total_usage.add(&resp.usage);
        let pricing = lookup_pricing_cached(&cfg.provider_id, &active_model);
        let cost = pricing.calculate_cost(&total_usage);
        let turn_cost = pricing.calculate_cost(&resp.usage);
        let _ = usage_log.record(&UsageRecord {
            timestamp: chrono::Utc::now(),
            session_id: session.session_id.clone(),
            provider: cfg.provider_id.clone(),
            model: active_model.clone(),
            input_tokens: resp.usage.input_tokens,
            output_tokens: resp.usage.output_tokens,
            cache_read_tokens: resp.usage.cache_read_input_tokens,
            cache_write_tokens: resp.usage.cache_creation_input_tokens,
            cost_usd: turn_cost,
        });
        let _ = event_tx.send(AgentEvent::UsageUpdated {
            usage: total_usage.clone(),
            cost_usd: cost,
        });

        // Parse raw-text tags (<think>, <thought>, <tool_call>, XML <invoke>, Gemma call:Tool{...})
        // into real ContentBlock::Thinking / ContentBlock::ToolUse blocks.
        let normalized_content = normalize_response_blocks(resp.content.clone(), &known_tool_names);

        let assistant_msg = Message {
            role: Role::Assistant,
            content: normalized_content.clone(),
        };
        let _ = session.append(Some(&active_model), &assistant_msg);
        messages.push(assistant_msg);

        let tool_uses: Vec<(String, String, Value)> = normalized_content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::ToolUse { id, name, input } => {
                    Some((id.clone(), name.clone(), input.clone()))
                }
                _ => None,
            })
            .collect();

        if tool_uses.is_empty() {
            if let Some(cp) = checkpoints.as_deref_mut() {
                cp.finish_turn();
                let _ = cp.save();
            }
            let _ = event_tx.send(AgentEvent::TurnComplete {
                stop_reason: resp.stop_reason,
                cost_usd: cost,
            });
            return Ok(total_usage);
        }

        if let Some(budget) = cfg.max_budget_usd
            && cost >= budget
        {
            if let Some(cp) = checkpoints.as_deref_mut() {
                cp.finish_turn();
                let _ = cp.save();
            }
            let _ = event_tx.send(AgentEvent::Info {
                message: format!("Reached budget limit (${cost:.4} >= ${budget:.2})"),
            });
            let _ = event_tx.send(AgentEvent::TurnComplete {
                stop_reason: Some("max_budget".into()),
                cost_usd: cost,
            });
            return Ok(total_usage);
        }

        let mut tool_results = Vec::new();
        for (id, name, input) in tool_uses {
            let summary = summarize_tool_call(&name, &input);
            let decision = permissions.evaluate(&name, &input);
            let allowed = match decision {
                PermissionDecision::Allow => true,
                PermissionDecision::Deny => false,
                PermissionDecision::Ask => {
                    if let Some(ask_fn) = perm_ask.as_mut() {
                        let _ = event_tx.send(AgentEvent::PermissionNeeded {
                            tool_use_id: id.clone(),
                            tool_name: name.clone(),
                            summary: summary.clone(),
                        });
                        let rx = ask_fn(PermissionRequest {
                            tool_use_id: id.clone(),
                            tool_name: name.clone(),
                            summary: summary.clone(),
                            input: input.clone(),
                        });
                        match rx.await.unwrap_or(PermissionResponse::Deny) {
                            PermissionResponse::AllowOnce => true,
                            PermissionResponse::AllowAlways => {
                                permissions.allow_for_session(&name);
                                true
                            }
                            PermissionResponse::Deny => false,
                        }
                    } else if let Some(ref prompt_tool) = cfg.permission_prompt_tool
                        && let Some(runtime) = mcp
                    {
                        let args = serde_json::json!({
                            "tool_name": name,
                            "input": input,
                            "summary": summary,
                        });
                        let resp = runtime.call_tool(prompt_tool, &args).await;
                        !resp.is_error && parse_permission_tool_allow(&resp.output)
                    } else {
                        false
                    }
                }
            };

            if !allowed {
                let output = format!("Permission denied for {name}({summary})");
                let _ = event_tx.send(AgentEvent::ToolFinished {
                    id: id.clone(),
                    name: name.clone(),
                    output: output.clone(),
                    is_error: true,
                    diff: None,
                });
                tool_results.push(ContentBlock::ToolResult {
                    tool_use_id: id,
                    content: output,
                    is_error: true,
                });
                continue;
            }

            if !cfg.bare {
                if cfg.include_hook_events {
                    let _ = event_tx.send(AgentEvent::Info {
                        message: format!("hook:PreToolUse:{name}"),
                    });
                }
                if let Err(reason) = run_hooks(&cfg.hooks, "PreToolUse", &name, &input).await {
                    let _ = event_tx.send(AgentEvent::ToolFinished {
                        id: id.clone(),
                        name: name.clone(),
                        output: reason.clone(),
                        is_error: true,
                        diff: None,
                    });
                    tool_results.push(ContentBlock::ToolResult {
                        tool_use_id: id,
                        content: reason,
                        is_error: true,
                    });
                    continue;
                }
            }

            // Record pre-write snapshot for /rewind support.
            if matches!(name.as_str(), "Write" | "Edit")
                && let Some(cp) = checkpoints.as_deref_mut()
                && let Some(raw_path) = input.get("file_path").and_then(Value::as_str)
            {
                let abs = {
                    let p = PathBuf::from(raw_path);
                    if p.is_absolute() { p } else { cfg.cwd.join(p) }
                };
                let _ = cp.record_file_before_write(&abs);
            }

            let _ = event_tx.send(AgentEvent::ToolStarted {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            });

            let mut result = if McpRuntime::is_mcp_tool(&name) {
                match mcp {
                    Some(runtime) => runtime.call_tool(&name, &input).await,
                    None => crate::types::ToolResult {
                        output: format!("MCP runtime not connected for tool {name}"),
                        is_error: true,
                        diff: None,
                    },
                }
            } else {
                execute_tool(&name, &input, &cfg.cwd, &cfg.add_dirs, cfg.restricted).await
            };

            // Tool-result deduplication: avoid resending unchanged Read outputs.
            if !result.is_error {
                match name.as_str() {
                    "Read" => {
                        if let Some(raw_path) = input.get("file_path").and_then(Value::as_str) {
                            let abs = {
                                let p = PathBuf::from(raw_path);
                                if p.is_absolute() { p } else { cfg.cwd.join(p) }
                            };
                            let offset = input.get("offset").and_then(Value::as_u64).unwrap_or(1);
                            let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(2000);
                            if let Some(stub) =
                                read_dedup.check_or_record(&abs, offset, limit, &result.output)
                            {
                                result.output = stub;
                            }
                        }
                    }
                    "Write" | "Edit" => {
                        if let Some(raw_path) = input.get("file_path").and_then(Value::as_str) {
                            let abs = {
                                let p = PathBuf::from(raw_path);
                                if p.is_absolute() { p } else { cfg.cwd.join(p) }
                            };
                            read_dedup.invalidate_path(&abs);
                        }
                    }
                    "Bash" => read_dedup.clear(),
                    _ => {}
                }
            }

            if !cfg.bare {
                if cfg.include_hook_events {
                    let _ = event_tx.send(AgentEvent::Info {
                        message: format!("hook:PostToolUse:{name}"),
                    });
                }
                let _ = run_hooks(&cfg.hooks, "PostToolUse", &name, &input).await;
            }

            let _ = event_tx.send(AgentEvent::ToolFinished {
                id: id.clone(),
                name: name.clone(),
                output: result.output.clone(),
                is_error: result.is_error,
                diff: result.diff.clone(),
            });
            tool_results.push(ContentBlock::ToolResult {
                tool_use_id: id,
                content: result.output,
                is_error: result.is_error,
            });
        }

        let tr_msg = Message {
            role: Role::User,
            content: tool_results,
        };
        let _ = session.append(Some(&active_model), &tr_msg);
        messages.push(tr_msg);
    }

    if let Some(cp) = checkpoints {
        cp.finish_turn();
        let _ = cp.save();
    }
    let cost = total_usage.estimated_cost_usd(&active_model);
    let _ = event_tx.send(AgentEvent::TurnComplete {
        stop_reason: Some("max_turns".into()),
        cost_usd: cost,
    });
    Ok(total_usage)
}

fn load_or_snapshot_system_prompt(cfg: &AgentConfig, session_id: &str) -> String {
    if !cfg.system_prompt_snapshot || cfg.bare {
        return build_system_prompt(cfg);
    }
    let path = dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("snapshots")
        .join(format!("{session_id}.system"));
    if let Ok(cached) = std::fs::read_to_string(&path)
        && !cached.is_empty()
    {
        return cached;
    }
    let rendered = build_system_prompt(cfg);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, &rendered);
    rendered
}

fn parse_permission_tool_allow(output: &str) -> bool {
    let trimmed = output.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if let Some(b) = val.get("behavior").and_then(Value::as_str) {
            return b.eq_ignore_ascii_case("allow");
        }
        if let Some(a) = val.get("allow").and_then(Value::as_bool) {
            return a;
        }
        if let Some(d) = val.get("decision").and_then(Value::as_str) {
            return d.eq_ignore_ascii_case("allow");
        }
    }
    trimmed.eq_ignore_ascii_case("allow") || trimmed.eq_ignore_ascii_case("yes")
}

/// Generate a short predicted next user prompt for `--prompt-suggestions`.
pub async fn suggest_next_prompt(
    provider: &AnyProvider,
    cfg: &AgentConfig,
    last_reply: &str,
) -> Option<String> {
    let excerpt: String = last_reply.chars().take(1200).collect();
    let msgs = vec![Message::user_text(format!(
        "Given the assistant reply below, predict the single most likely short next user prompt \
         (max 12 words, plain text, no quotes):\n\n{excerpt}"
    ))];
    let req = StreamRequest {
        model: &cfg.model,
        system: "Return only one short suggested next prompt.",
        messages: &msgs,
        tools: &[],
        effort: EffortLevel::Low,
        thinking_mode: ThinkingMode::Disabled,
        thinking_display: None,
        thinking_budget_override: None,
        max_tokens: Some(64),
        task_budget: None,
        betas: &cfg.betas,
        fast_mode: true,
        cache_ttl: None,
    };
    let mut out = String::new();
    provider
        .stream_message(&req, |d| {
            if let StreamDelta::Text(t) = d {
                out.push_str(&t);
            }
        })
        .await
        .ok()?;
    let trimmed = out.trim().trim_matches('"').to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Returns `true` when an API error message indicates rate limiting or usage/quota exhaustion.
pub fn is_rate_limit_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    [
        "429",
        "rate_limit",
        "rate limit",
        "weekly limit",
        "usage limit",
        "quota exceeded",
        "too many requests",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// Extracts a `resets ...` hint clause from a rate-limit error message, stopping cleanly at an
/// unmatched `)`, newline, literal `\n`, or closing double quote.
pub fn extract_rate_limit_reset(msg: &str) -> Option<String> {
    let bytes = msg.as_bytes();
    let needle = b"resets";
    let mut search_from = 0;

    while search_from + needle.len() <= bytes.len() {
        let Some(rel) = bytes[search_from..]
            .windows(needle.len())
            .position(|w| w.eq_ignore_ascii_case(needle))
        else {
            break;
        };
        let start = search_from + rel;
        let after = start + needle.len();
        search_from = after;

        let valid_before = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        if !valid_before || after >= bytes.len() {
            continue;
        }
        let next = bytes[after];
        if !matches!(next, b' ' | b'\t' | b':') {
            continue;
        }

        let mut rest = &msg[after..];
        rest = rest.trim_start_matches([' ', '\t', ':']);
        if rest.is_empty() {
            continue;
        }

        let mut end = rest.len();
        let mut paren_depth: usize = 0;
        let mut chars = rest.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\n' | '\r' | '"' => {
                    end = idx;
                    break;
                }
                '\\' if matches!(chars.peek(), Some((_, 'n' | 'r'))) => {
                    end = idx;
                    break;
                }
                '(' => paren_depth = paren_depth.saturating_add(1),
                ')' => {
                    if paren_depth == 0 {
                        end = idx;
                        break;
                    }
                    paren_depth -= 1;
                }
                _ => {}
            }
        }

        let extracted = rest[..end].trim().trim_end_matches(['.', ',', ';']).trim();
        if !extracted.is_empty() {
            return Some(extracted.to_string());
        }
    }

    None
}

/// Formats a raw provider/API error (including multi-line Anthropic/OpenAI/Gemini JSON error
/// bodies) into a concise single-line summary.
pub fn format_api_error_one_line(provider: &str, raw: &str) -> String {
    const MAX_MSG_CHARS: usize = 240;

    let prefix_http = extract_http_status_code(raw);
    let prefix_provider = extract_prefix_provider(raw);
    let prov = {
        let p = provider.trim();
        if !p.is_empty() {
            p
        } else {
            prefix_provider.unwrap_or("")
        }
    };

    let (json_http, err_type, err_msg) = parse_json_error_fields(raw);
    let http_code = prefix_http.or(json_http);

    let message = match err_msg {
        Some(m) => collapse_one_line(&m),
        None => collapse_one_line(raw),
    };
    let message = truncate_chars(&message, MAX_MSG_CHARS);

    let mut header = String::new();
    if !prov.is_empty() {
        header.push_str(prov);
    }
    if let Some(code) = http_code {
        if !header.is_empty() {
            header.push(' ');
        }
        header.push_str(&format!("HTTP {code}"));
    }
    if let Some(kind) = err_type {
        let kind_clean = collapse_one_line(&kind);
        if !kind_clean.is_empty() {
            if !header.is_empty() {
                header.push(' ');
            }
            header.push_str(&format!("({kind_clean})"));
        }
    }

    if header.is_empty() {
        message
    } else if message.is_empty() {
        header
    } else {
        format!("{header}: {message}")
    }
}

fn extract_http_status_code(raw: &str) -> Option<u16> {
    for prefix in ["API error ", "HTTP "] {
        let mut offset = 0;
        while let Some(rel) = raw[offset..].find(prefix) {
            let start = offset + rel + prefix.len();
            let rest = &raw[start..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() == 3
                && let Ok(code) = digits.parse::<u16>()
                && (100..=599).contains(&code)
            {
                return Some(code);
            }
            offset = start;
        }
    }
    None
}

fn extract_prefix_provider(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix("API error ")?;
    let after_code = rest
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start();
    let inside = after_code.strip_prefix('(')?;
    let end = inside.find(')')?;
    let prov = inside[..end].trim();
    if prov.is_empty() { None } else { Some(prov) }
}

fn parse_json_error_fields(raw: &str) -> (Option<u16>, Option<String>, Option<String>) {
    let (Some(start), Some(end)) = (raw.find('{'), raw.rfind('}')) else {
        return (None, None, None);
    };
    if end <= start {
        return (None, None, None);
    }
    let slice = &raw[start..=end];
    let Ok(val) = serde_json::from_str::<Value>(slice) else {
        return (None, None, None);
    };

    let err_obj = val.get("error").filter(|v| v.is_object());
    let json_http = err_obj
        .and_then(|e| e.get("code"))
        .and_then(Value::as_u64)
        .or_else(|| val.get("status").and_then(Value::as_u64))
        .and_then(|n| u16::try_from(n).ok())
        .filter(|code| (100..=599).contains(code));

    let err_type = err_obj
        .and_then(|e| {
            e.get("type")
                .or_else(|| e.get("status"))
                .or_else(|| e.get("code"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            val.get("type")
                .and_then(Value::as_str)
                .filter(|t| !t.eq_ignore_ascii_case("error"))
        })
        .map(str::to_string);

    let err_msg = err_obj
        .and_then(|e| e.get("message").and_then(Value::as_str))
        .or_else(|| val.get("error").and_then(Value::as_str))
        .or_else(|| val.get("message").and_then(Value::as_str))
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());

    (json_http, err_type, err_msg)
}

fn collapse_one_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_error_detection() {
        assert!(is_rate_limit_error("API error 429 (anthropic): limit"));
        assert!(is_rate_limit_error("error: rate_limit_error"));
        assert!(is_rate_limit_error("Rate limit reached"));
        assert!(is_rate_limit_error("You hit your weekly limit."));
        assert!(is_rate_limit_error("Monthly usage limit exceeded"));
        assert!(is_rate_limit_error("Quota exceeded for project"));
        assert!(is_rate_limit_error("Too many requests, slow down"));
        assert!(!is_rate_limit_error("API error 500: internal server error"));
        assert!(!is_rate_limit_error("connection timed out"));
    }

    #[test]
    fn extract_rate_limit_reset_parses_clauses() {
        assert_eq!(
            extract_rate_limit_reset(
                "You've hit your limit (resets Jan 6, 2027 at 2pm). Try later."
            )
            .as_deref(),
            Some("Jan 6, 2027 at 2pm")
        );
        assert_eq!(
            extract_rate_limit_reset(
                "Weekly limit reached · resets Jan 6, 2027 at 2pm (UTC)\nDetails..."
            )
            .as_deref(),
            Some("Jan 6, 2027 at 2pm (UTC)")
        );
        assert_eq!(
            extract_rate_limit_reset(
                r#"{"error":{"message":"Usage limit reached, resets: 2027-01-06T14:00Z.\nPlease wait"}}"#
            )
            .as_deref(),
            Some("2027-01-06T14:00Z")
        );
        assert_eq!(extract_rate_limit_reset("presets are invalid"), None);
        assert_eq!(extract_rate_limit_reset("HTTP 429 rate limited"), None);
    }

    #[test]
    fn format_api_error_one_line_compacts_json_and_multiline() {
        let anthropic_raw = "API error 429 (anthropic): {\n  \"type\": \"error\",\n  \"error\": {\n    \"type\": \"rate_limit_error\",\n    \"message\": \"This request would exceed your account's rate limit.\"\n  }\n}";
        let formatted = format_api_error_one_line("anthropic", anthropic_raw);
        assert_eq!(
            formatted,
            "anthropic HTTP 429 (rate_limit_error): This request would exceed your account's rate limit."
        );
        assert!(!formatted.contains('\n'));

        let openai_raw = r#"API error 429 (openai): {"error":{"message":"You exceeded your current quota.","type":"insufficient_quota","code":"insufficient_quota"}}"#;
        assert_eq!(
            format_api_error_one_line("openai", openai_raw),
            "openai HTTP 429 (insufficient_quota): You exceeded your current quota."
        );

        let gemini_raw = r#"{"error":{"code":429,"message":"Resource exhausted","status":"RESOURCE_EXHAUSTED"}}"#;
        assert_eq!(
            format_api_error_one_line("gemini", gemini_raw),
            "gemini HTTP 429 (RESOURCE_EXHAUSTED): Resource exhausted"
        );

        let multiline = "connection reset\n  by peer\n  while reading";
        let plain = format_api_error_one_line("ollama", multiline);
        assert_eq!(plain, "ollama: connection reset by peer while reading");
        assert!(!plain.contains('\n'));
    }
}
