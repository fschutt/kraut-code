use crate::types::ToolResult;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use regex::RegexBuilder;
use serde_json::{Value, json};
use similar::TextDiff;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

pub const DEFAULT_TOOLS: &[&str] = &["Read", "Write", "Edit", "Bash", "Glob", "Grep"];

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
        tools.retain(|t| !matches!(t.as_str(), "Bash" | "PowerShell" | "WebFetch"));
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
