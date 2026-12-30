use crate::types::ToolResult;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use regex::RegexBuilder;
use serde_json::{Value, json};
use similar::TextDiff;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

pub const DEFAULT_TOOLS: &[&str] = &[
    "Read",
    "Write",
    "Edit",
    "Bash",
    "Glob",
    "Grep",
    "WebSearch",
    "WebFetch",
];

pub fn resolve_enabled_tools(requested: Option<&str>, restricted: bool) -> Vec<String> {
    let mut tools: Vec<String> = match requested {
        None | Some("default") => DEFAULT_TOOLS.iter().map(|s| s.to_string()).collect(),
        Some("") => Vec::new(),
        Some(list) => list
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
    };
    if restricted && requested.is_none() {
        tools.retain(|t| !matches!(t.as_str(), "Bash" | "PowerShell" | "WebFetch" | "WebSearch"));
    }
    tools
}

pub fn tool_definitions(enabled: &[String]) -> Vec<Value> {
    let all = vec![
        (
            "Read",
            json!({
                "name": "Read",
                "description": "Read a file from the local filesystem with line numbers.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string", "description": "Path to the file (absolute or relative to cwd)." },
                        "offset": { "type": "integer", "description": "1-based start line." },
                        "limit": { "type": "integer", "description": "Maximum number of lines to read." }
                    },
                    "required": ["file_path"]
                }
            }),
        ),
        (
            "Write",
            json!({
                "name": "Write",
                "description": "Write full contents to a file, creating parent directories if needed.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["file_path", "content"]
                }
            }),
        ),
        (
            "Edit",
            json!({
                "name": "Edit",
                "description": "Perform an exact string replacement in an existing file.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "old_string": { "type": "string" },
                        "new_string": { "type": "string" },
                        "replace_all": { "type": "boolean" }
                    },
                    "required": ["file_path", "old_string", "new_string"]
                }
            }),
        ),
        (
            "Bash",
            json!({
                "name": "Bash",
                "description": "Execute a shell command in the working directory.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string" },
                        "timeout_ms": { "type": "integer", "description": "Timeout in milliseconds (default 120000)." }
                    },
                    "required": ["command"]
                }
            }),
        ),
        (
            "Glob",
            json!({
                "name": "Glob",
                "description": "Find files matching a glob pattern, respecting .gitignore.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }),
        ),
        (
            "Grep",
            json!({
                "name": "Grep",
                "description": "Search file contents with a regular expression, respecting .gitignore.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string" },
                        "case_insensitive": { "type": "boolean" },
                        "glob": { "type": "string" }
                    },
                    "required": ["pattern"]
                }
            }),
        ),
        (
            "WebSearch",
            json!({
                "name": "WebSearch",
                "description": "Search the web. Uses Brave Search API (BRAVE_API_KEY / keyring 'brave'), Brave x402 agentic endpoint (KRAUT_BRAVE_X402=1 / KRAUT_X402_PAYMENT_HEADER), local Chrome CDP probe (KRAUT_CDP_URL), or keyless DuckDuckGo HTML fallback.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query." },
                        "count": { "type": "integer", "description": "Maximum number of results (1-10, default 5)." }
                    },
                    "required": ["query"]
                }
            }),
        ),
        (
            "WebFetch",
            json!({
                "name": "WebFetch",
                "description": "Fetch an HTTP(S) URL and return readable plain text (scripts, styles, and HTML tags stripped).",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Full http:// or https:// URL." },
                        "max_chars": { "type": "integer", "description": "Maximum output characters (default 16000)." }
                    },
                    "required": ["url"]
                }
            }),
        ),
    ];

    all.into_iter()
        .filter(|(name, _)| enabled.iter().any(|e| e.eq_ignore_ascii_case(name)))
        .map(|(_, schema)| schema)
        .collect()
}

pub fn summarize_tool_call(name: &str, input: &Value) -> String {
    match name {
        "Bash" => input
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(120)
            .collect(),
        "Read" | "Write" | "Edit" => input
            .get("file_path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        "Glob" | "Grep" => input
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        "WebSearch" => input
            .get("query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(120)
            .collect(),
        "WebFetch" => input
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(120)
            .collect(),
        _ => input.to_string().chars().take(100).collect(),
    }
}

pub async fn execute_tool(
    name: &str,
    input: &Value,
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    restricted: bool,
) -> ToolResult {
    match name {
        "Read" => tool_read(input, cwd, allowed_dirs, restricted).await,
        "Write" => tool_write(input, cwd, allowed_dirs, restricted).await,
        "Edit" => tool_edit(input, cwd, allowed_dirs, restricted).await,
        "Bash" => tool_bash(input, cwd).await,
        "Glob" => tool_glob(input, cwd).await,
        "Grep" => tool_grep(input, cwd).await,
        "WebSearch" => tool_web_search(input).await,
        "WebFetch" => tool_web_fetch(input).await,
        other => ToolResult {
            output: format!("Unknown tool: {other}"),
            is_error: true,
            diff: None,
        },
    }
}

fn resolve_path(
    raw: &str,
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    restricted: bool,
) -> Result<PathBuf, String> {
    let p = Path::new(raw);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        cwd.join(p)
    };
    if restricted {
        let canonical_cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        let check_path = if abs.exists() {
            abs.canonicalize().unwrap_or_else(|_| abs.clone())
        } else {
            abs.parent()
                .and_then(|par| par.canonicalize().ok())
                .map(|par| par.join(abs.file_name().unwrap_or_default()))
                .unwrap_or_else(|| abs.clone())
        };
        let in_cwd = check_path.starts_with(&canonical_cwd);
        let in_extra = allowed_dirs.iter().any(|d| {
            let cd = d.canonicalize().unwrap_or_else(|_| d.clone());
            check_path.starts_with(cd)
        });
        if !in_cwd && !in_extra {
            return Err(format!(
                "restricted mode: path '{}' is outside allowed directories",
                abs.display()
            ));
        }
    }
    Ok(abs)
}

async fn tool_read(
    input: &Value,
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    restricted: bool,
) -> ToolResult {
    let Some(raw) = input.get("file_path").and_then(Value::as_str) else {
        return ToolResult {
            output: "missing required parameter 'file_path'".into(),
            is_error: true,
            diff: None,
        };
    };
    let path = match resolve_path(raw, cwd, allowed_dirs, restricted) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                output: e,
                is_error: true,
                diff: None,
            };
        }
    };
    let content = match tokio::fs::read_to_string(&path).await {
        Ok(c) => c,
        Err(e) => {
            return ToolResult {
                output: format!("Failed to read {}: {e}", path.display()),
                is_error: true,
                diff: None,
            };
        }
    };
    let offset = input
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let limit = input.get("limit").and_then(Value::as_u64).unwrap_or(2000) as usize;
    let lines: Vec<String> = content
        .lines()
        .enumerate()
        .skip(offset - 1)
        .take(limit)
        .map(|(i, line)| format!("{:>6}\t{}", i + 1, line))
        .collect();
    ToolResult {
        output: lines.join("\n"),
        is_error: false,
        diff: None,
    }
}

async fn tool_write(
    input: &Value,
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    restricted: bool,
) -> ToolResult {
    let (Some(raw), Some(content)) = (
        input.get("file_path").and_then(Value::as_str),
        input.get("content").and_then(Value::as_str),
    ) else {
        return ToolResult {
            output: "missing required parameters 'file_path' and/or 'content'".into(),
            is_error: true,
            diff: None,
        };
    };
    let path = match resolve_path(raw, cwd, allowed_dirs, restricted) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                output: e,
                is_error: true,
                diff: None,
            };
        }
    };
    let old = tokio::fs::read_to_string(&path).await.unwrap_or_default();
    if let Some(parent) = path.parent()
        && let Err(e) = tokio::fs::create_dir_all(parent).await
    {
        return ToolResult {
            output: format!("Failed to create parent dir {}: {e}", parent.display()),
            is_error: true,
            diff: None,
        };
    }
    if let Err(e) = tokio::fs::write(&path, content).await {
        return ToolResult {
            output: format!("Failed to write {}: {e}", path.display()),
            is_error: true,
            diff: None,
        };
    }
    let diff = make_diff(&path, &old, content);
    ToolResult {
        output: format!("Wrote {} bytes to {}", content.len(), path.display()),
        is_error: false,
        diff: Some(diff),
    }
}

async fn tool_edit(
    input: &Value,
    cwd: &Path,
    allowed_dirs: &[PathBuf],
    restricted: bool,
) -> ToolResult {
    let (Some(raw), Some(old_s), Some(new_s)) = (
        input.get("file_path").and_then(Value::as_str),
        input.get("old_string").and_then(Value::as_str),
        input.get("new_string").and_then(Value::as_str),
    ) else {
        return ToolResult {
            output: "missing required parameters 'file_path', 'old_string', 'new_string'".into(),
            is_error: true,
            diff: None,
        };
    };
    let replace_all = input
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let path = match resolve_path(raw, cwd, allowed_dirs, restricted) {
        Ok(p) => p,
        Err(e) => {
            return ToolResult {
                output: e,
                is_error: true,
                diff: None,
            };
        }
    };
    let content = match tokio::fs::read_to_string(&path).await {
        Ok(c) => c,
        Err(e) => {
            return ToolResult {
                output: format!("Failed to read {}: {e}", path.display()),
                is_error: true,
                diff: None,
            };
        }
    };
    let count = content.matches(old_s).count();
    if count == 0 {
        return ToolResult {
            output: format!("old_string not found in {}", path.display()),
            is_error: true,
            diff: None,
        };
    }
    if count > 1 && !replace_all {
        return ToolResult {
            output: format!(
                "old_string matched {count} times in {}; provide more context or set replace_all: true",
                path.display()
            ),
            is_error: true,
            diff: None,
        };
    }
    let updated = if replace_all {
        content.replace(old_s, new_s)
    } else {
        content.replacen(old_s, new_s, 1)
    };
    if let Err(e) = tokio::fs::write(&path, &updated).await {
        return ToolResult {
            output: format!("Failed to write {}: {e}", path.display()),
            is_error: true,
            diff: None,
        };
    }
    let diff = make_diff(&path, &content, &updated);
    ToolResult {
        output: format!(
            "Updated {} ({} replacement{})",
            path.display(),
            if replace_all { count } else { 1 },
            if replace_all && count > 1 { "s" } else { "" }
        ),
        is_error: false,
        diff: Some(diff),
    }
}

async fn tool_bash(input: &Value, cwd: &Path) -> ToolResult {
    let Some(cmd) = input.get("command").and_then(Value::as_str) else {
        return ToolResult {
            output: "missing required parameter 'command'".into(),
            is_error: true,
            diff: None,
        };
    };
    let timeout_ms = input
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .unwrap_or(120_000)
        .min(600_000);

    let fut = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(cwd)
        .output();

    match tokio::time::timeout(Duration::from_millis(timeout_ms), fut).await {
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let mut combined = String::new();
            if !stdout.is_empty() {
                combined.push_str(&stdout);
            }
            if !stderr.is_empty() {
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&stderr);
            }
            if combined.len() > 30_000 {
                combined.truncate(30_000);
                combined.push_str("\n... [output truncated]");
            }
            let code = out.status.code().unwrap_or(-1);
            if !out.status.success() {
                combined.push_str(&format!("\n[exit code {code}]"));
            }
            ToolResult {
                output: if combined.trim().is_empty() {
                    format!("[exit code {code}]")
                } else {
                    combined
                },
                is_error: !out.status.success(),
                diff: None,
            }
        }
        Ok(Err(e)) => ToolResult {
            output: format!("Failed to spawn shell: {e}"),
            is_error: true,
            diff: None,
        },
        Err(_) => ToolResult {
            output: format!("Command timed out after {timeout_ms}ms"),
            is_error: true,
            diff: None,
        },
    }
}

async fn tool_glob(input: &Value, cwd: &Path) -> ToolResult {
    let Some(pattern) = input.get("pattern").and_then(Value::as_str) else {
        return ToolResult {
            output: "missing required parameter 'pattern'".into(),
            is_error: true,
            diff: None,
        };
    };
    let root = input
        .get("path")
        .and_then(Value::as_str)
        .map(|p| {
            let pb = Path::new(p);
            if pb.is_absolute() {
                pb.to_path_buf()
            } else {
                cwd.join(pb)
            }
        })
        .unwrap_or_else(|| cwd.to_path_buf());

    let glob = match Glob::new(pattern) {
        Ok(g) => g,
        Err(e) => {
            return ToolResult {
                output: format!("Invalid glob pattern: {e}"),
                is_error: true,
                diff: None,
            };
        }
    };
    let mut b = GlobSetBuilder::new();
    b.add(glob);
    let set = match b.build() {
        Ok(s) => s,
        Err(e) => {
            return ToolResult {
                output: format!("Glob build error: {e}"),
                is_error: true,
                diff: None,
            };
        }
    };

    let mut matches = Vec::new();
    for entry in WalkBuilder::new(&root).hidden(false).build().flatten() {
        if entry.file_type().is_some_and(|ft| ft.is_file()) {
            let rel = entry.path().strip_prefix(&root).unwrap_or(entry.path());
            if set.is_match(rel) {
                matches.push(rel.display().to_string());
                if matches.len() >= 500 {
                    break;
                }
            }
        }
    }
    matches.sort();
    ToolResult {
        output: if matches.is_empty() {
            "No files matched.".into()
        } else {
            matches.join("\n")
        },
        is_error: false,
        diff: None,
    }
}

async fn tool_grep(input: &Value, cwd: &Path) -> ToolResult {
    let Some(pattern) = input.get("pattern").and_then(Value::as_str) else {
        return ToolResult {
            output: "missing required parameter 'pattern'".into(),
            is_error: true,
            diff: None,
        };
    };
    let case_insensitive = input
        .get("case_insensitive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let root = input
        .get("path")
        .and_then(Value::as_str)
        .map(|p| {
            let pb = Path::new(p);
            if pb.is_absolute() {
                pb.to_path_buf()
            } else {
                cwd.join(pb)
            }
        })
        .unwrap_or_else(|| cwd.to_path_buf());

    let re = match RegexBuilder::new(pattern)
        .case_insensitive(case_insensitive)
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            return ToolResult {
                output: format!("Invalid regex: {e}"),
                is_error: true,
                diff: None,
            };
        }
    };

    let glob_set = input
        .get("glob")
        .and_then(Value::as_str)
        .and_then(|g| Glob::new(g).ok())
        .and_then(|g| {
            let mut b = GlobSetBuilder::new();
            b.add(g);
            b.build().ok()
        });

    let mut results = Vec::new();
    for entry in WalkBuilder::new(&root).hidden(false).build().flatten() {
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let rel = entry.path().strip_prefix(&root).unwrap_or(entry.path());
        if let Some(gs) = &glob_set
            && !gs.is_match(rel)
        {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        for (i, line) in content.lines().enumerate() {
            if re.is_match(line) {
                results.push(format!("{}:{}:{}", rel.display(), i + 1, line));
                if results.len() >= 300 {
                    results.push("... [results truncated at 300 matches]".into());
                    return ToolResult {
                        output: results.join("\n"),
                        is_error: false,
                        diff: None,
                    };
                }
            }
        }
    }
    ToolResult {
        output: if results.is_empty() {
            "No matches found.".into()
        } else {
            results.join("\n")
        },
        is_error: false,
        diff: None,
    }
}

fn make_diff(path: &Path, old: &str, new: &str) -> String {
    TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(2)
        .header(
            &format!("a/{}", path.display()),
            &format!("b/{}", path.display()),
        )
        .to_string()
}

fn web_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(concat!("kraut-code/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

async fn tool_web_search(input: &Value) -> ToolResult {
    let Some(query) = input
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
    else {
        return ToolResult {
            output: "missing required parameter 'query'".into(),
            is_error: true,
            diff: None,
        };
    };
    let count = input
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(5)
        .clamp(1, 10) as usize;

    let client = match web_client(20) {
        Ok(c) => c,
        Err(e) => {
            return ToolResult {
                output: e,
                is_error: true,
                diff: None,
            };
        }
    };

    // 1. Brave Search API (env BRAVE_API_KEY or OS keyring entry "brave").
    let brave_key = std::env::var("BRAVE_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| kraut_config::get_api_key("brave"));

    if let Some(key) = brave_key {
        let resp = client
            .get("https://api.search.brave.com/res/v1/web/search")
            .query(&[("q", query), ("count", &count.to_string())])
            .header("X-Subscription-Token", key)
            .header("Accept", "application/json")
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => match r.json::<Value>().await {
                Ok(val) => {
                    return ToolResult {
                        output: format_search_results(
                            "Brave Search",
                            &parse_brave_results(&val, count),
                        ),
                        is_error: false,
                        diff: None,
                    };
                }
                Err(e) => {
                    return ToolResult {
                        output: format!("Brave Search JSON error: {e}"),
                        is_error: true,
                        diff: None,
                    };
                }
            },
            Ok(r) => {
                let status = r.status();
                let body = r.text().await.unwrap_or_default();
                return ToolResult {
                    output: format!(
                        "Brave Search HTTP {status}: {}",
                        body.chars().take(400).collect::<String>()
                    ),
                    is_error: true,
                    diff: None,
                };
            }
            Err(e) => {
                return ToolResult {
                    output: format!("Brave Search request failed: {e}"),
                    is_error: true,
                    diff: None,
                };
            }
        }
    }

    // 2. Brave x402 agentic endpoint (pay-per-query $0.005 USDC on Base; opt-in or pre-signed header).
    let x402_header = std::env::var("KRAUT_X402_PAYMENT_HEADER")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let x402_opt_in = matches!(
        std::env::var("KRAUT_BRAVE_X402").ok().as_deref(),
        Some("1" | "true" | "yes" | "on")
    );
    if x402_header.is_some() || x402_opt_in {
        let endpoint = std::env::var("KRAUT_BRAVE_X402_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://search.agent.s.brave.app/res/v1/web/search".to_string());
        let mut req = client
            .get(&endpoint)
            .query(&[("q", query), ("count", &count.to_string())])
            .header("Accept", "application/json");
        if let Some(payment) = x402_header {
            req = req.header("X-PAYMENT", payment);
        }
        match req.send().await {
            Ok(r) if r.status().is_success() => {
                let receipt = r
                    .headers()
                    .get("x-payment-response")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                match r.json::<Value>().await {
                    Ok(val) => {
                        let mut out = format_search_results(
                            "Brave Search (x402)",
                            &parse_brave_results(&val, count),
                        );
                        if let Some(rec) = receipt {
                            out.push_str(&format!("\n\nx402 receipt: {rec}"));
                        }
                        return ToolResult {
                            output: out,
                            is_error: false,
                            diff: None,
                        };
                    }
                    Err(e) => {
                        return ToolResult {
                            output: format!("Brave x402 JSON error: {e}"),
                            is_error: true,
                            diff: None,
                        };
                    }
                }
            }
            Ok(r) if r.status() == reqwest::StatusCode::PAYMENT_REQUIRED => {
                let body = r.text().await.unwrap_or_default();
                return ToolResult {
                    output: format!(
                        "Brave x402 HTTP 402 Payment Required ($0.005/query via USDC on Base).\n\
                         Settle the challenge with a compatible x402 wallet (e.g. `purl`) and retry with KRAUT_X402_PAYMENT_HEADER, \
                         or store a Brave key in keyring via `kraut auth login --provider brave --key <KEY>`.\n\
                         Challenge: {}",
                        body.chars().take(600).collect::<String>()
                    ),
                    is_error: true,
                    diff: None,
                };
            }
            Ok(r) => {
                let status = r.status();
                let body = r.text().await.unwrap_or_default();
                return ToolResult {
                    output: format!(
                        "Brave x402 HTTP {status}: {}",
                        body.chars().take(400).collect::<String>()
                    ),
                    is_error: true,
                    diff: None,
                };
            }
            Err(e) => {
                return ToolResult {
                    output: format!("Brave x402 request failed: {e}"),
                    is_error: true,
                    diff: None,
                };
            }
        }
    }

    // 3. Probe local Chrome CDP (informational note if running, then fall through to keyless search).
    let cdp_note = probe_local_cdp().await;

    // 4. Keyless DuckDuckGo HTML fallback.
    let resp = client
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query)])
        .send()
        .await;
    match resp {
        Ok(r) if r.status().is_success() => {
            let html = r.text().await.unwrap_or_default();
            let parsed = parse_ddg_html(&html, count);
            let mut out = format_search_results("WebSearch (DuckDuckGo fallback)", &parsed);
            if let Some(cdp) = cdp_note {
                out.push_str(&format!("\n\nNote: {cdp}"));
            }
            ToolResult {
                output: out,
                is_error: false,
                diff: None,
            }
        }
        Ok(r) => ToolResult {
            output: format!("WebSearch fallback HTTP {}", r.status()),
            is_error: true,
            diff: None,
        },
        Err(e) => ToolResult {
            output: format!("WebSearch failed: {e}"),
            is_error: true,
            diff: None,
        },
    }
}

async fn probe_local_cdp() -> Option<String> {
    let base = std::env::var("KRAUT_CDP_URL")
        .ok()
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:9222".to_string());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(400))
        .build()
        .ok()?;
    let resp = client
        .get(format!("{base}/json/version"))
        .send()
        .await
        .ok()?;
    if resp.status().is_success() {
        Some(format!("local Chrome CDP detected at {base}"))
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SearchHit {
    title: String,
    url: String,
    snippet: String,
}

fn parse_brave_results(val: &Value, count: usize) -> Vec<SearchHit> {
    val.get("web")
        .and_then(|w| w.get("results"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .take(count)
                .map(|r| SearchHit {
                    title: r
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    url: r
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    snippet: html_to_text(
                        r.get("description").and_then(Value::as_str).unwrap_or(""),
                    ),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_ddg_html(html: &str, count: usize) -> Vec<SearchHit> {
    let link_re = regex::Regex::new(
        r#"(?is)<a[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#,
    )
    .expect("valid link regex");
    let snip_re =
        regex::Regex::new(r#"(?is)<a[^>]*class="[^"]*result__snippet[^"]*"[^>]*>(.*?)</a>"#)
            .expect("valid snippet regex");

    let snippets: Vec<String> = snip_re
        .captures_iter(html)
        .map(|c| html_to_text(&c[1]))
        .collect();

    link_re
        .captures_iter(html)
        .take(count)
        .enumerate()
        .map(|(i, c)| {
            let raw_url = decode_html_entities(&c[1]);
            let url = unwrap_ddg_redirect(&raw_url);
            SearchHit {
                title: html_to_text(&c[2]),
                url,
                snippet: snippets.get(i).cloned().unwrap_or_default(),
            }
        })
        .collect()
}

fn unwrap_ddg_redirect(url: &str) -> String {
    if let Some(pos) = url.find("uddg=") {
        let encoded = url[pos + 5..].split('&').next().unwrap_or("");
        return percent_decode(encoded);
    }
    url.to_string()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn format_search_results(engine: &str, hits: &[SearchHit]) -> String {
    if hits.is_empty() {
        return format!("{engine}: no results found.");
    }
    let mut out = format!("{engine} ({} result(s)):\n", hits.len());
    for (i, h) in hits.iter().enumerate() {
        out.push_str(&format!("\n{}. {}\n   {}\n", i + 1, h.title, h.url));
        if !h.snippet.is_empty() {
            out.push_str(&format!("   {}\n", h.snippet));
        }
    }
    out
}

async fn tool_web_fetch(input: &Value) -> ToolResult {
    let Some(url) = input.get("url").and_then(Value::as_str).map(str::trim) else {
        return ToolResult {
            output: "missing required parameter 'url'".into(),
            is_error: true,
            diff: None,
        };
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return ToolResult {
            output: format!("WebFetch only supports http:// and https:// URLs (got '{url}')"),
            is_error: true,
            diff: None,
        };
    }
    let max_chars = input
        .get("max_chars")
        .and_then(Value::as_u64)
        .unwrap_or(16_000)
        .clamp(200, 100_000) as usize;

    let client = match web_client(20) {
        Ok(c) => c,
        Err(e) => {
            return ToolResult {
                output: e,
                is_error: true,
                diff: None,
            };
        }
    };
    match client.get(url).send().await {
        Ok(r) => {
            let status = r.status();
            let content_type = r
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            let body = match r.text().await {
                Ok(t) => t,
                Err(e) => {
                    return ToolResult {
                        output: format!("WebFetch failed reading body: {e}"),
                        is_error: true,
                        diff: None,
                    };
                }
            };
            let cleaned = if content_type.contains("html") || body.contains("<html") {
                html_to_text(&body)
            } else {
                body
            };
            let truncated = cleaned.chars().count() > max_chars;
            let mut out: String = cleaned.chars().take(max_chars).collect();
            if truncated {
                out.push_str(&format!("\n\n... [truncated at {max_chars} chars]"));
            }
            ToolResult {
                output: format!("HTTP {status} — {url}\n\n{out}"),
                is_error: !status.is_success(),
                diff: None,
            }
        }
        Err(e) => ToolResult {
            output: format!("WebFetch request failed: {e}"),
            is_error: true,
            diff: None,
        },
    }
}

fn html_to_text(html: &str) -> String {
    let strip_blocks = regex::Regex::new(
        r"(?is)<(script|style|noscript|svg)[^>]*>.*?</(script|style|noscript|svg)>|<!--.*?-->",
    )
    .expect("valid block regex");
    let tag_re = regex::Regex::new(r"(?is)<[^>]+>").expect("valid tag regex");
    let ws_re = regex::Regex::new(r"[ \t\r\n]+").expect("valid ws regex");

    let no_blocks = strip_blocks.replace_all(html, " ");
    let no_tags = tag_re.replace_all(&no_blocks, " ");
    let decoded = decode_html_entities(&no_tags);
    ws_re.replace_all(&decoded, " ").trim().to_string()
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_to_text_strips_scripts_styles_and_decodes_entities() {
        let html = "<html><head><style>body{color:red}</style><script>alert(1)</script></head>\
                    <body><h1>Hello &amp; Welcome</h1><!-- secret --><p>Rust &lt;3</p></body></html>";
        assert_eq!(html_to_text(html), "Hello & Welcome Rust <3");
    }

    #[test]
    fn parse_brave_results_extracts_title_url_and_description() {
        let payload = json!({
            "web": {
                "results": [
                    {
                        "title": "Kraut Code",
                        "url": "https://krautcode.app",
                        "description": "<b>Fast</b> &amp; clean"
                    }
                ]
            }
        });
        let hits = parse_brave_results(&payload, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Kraut Code");
        assert_eq!(hits[0].url, "https://krautcode.app");
        assert_eq!(hits[0].snippet, "Fast & clean");
    }

    #[test]
    fn parse_ddg_html_extracts_results_and_unwraps_redirect() {
        let html = r#"<a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fkrautcode.app%2Fdocs&amp;rut=1">Kraut Docs</a>
                      <a class="result__snippet">Single-binary <b>Rust</b> CLI</a>"#;
        let hits = parse_ddg_html(html, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Kraut Docs");
        assert_eq!(hits[0].url, "https://krautcode.app/docs");
        assert_eq!(hits[0].snippet, "Single-binary Rust CLI");
    }

    #[tokio::test]
    async fn web_fetch_rejects_non_http_schemes() {
        let res = tool_web_fetch(&json!({ "url": "file:///etc/passwd" })).await;
        assert!(res.is_error);
        assert!(res.output.contains("http:// and https://"));
    }

    #[test]
    fn restricted_mode_excludes_web_tools() {
        let tools = resolve_enabled_tools(None, true);
        assert!(!tools.iter().any(|t| t == "WebSearch"));
        assert!(!tools.iter().any(|t| t == "WebFetch"));
        assert!(!tools.iter().any(|t| t == "Bash"));
    }
}
