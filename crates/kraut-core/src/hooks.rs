use kraut_config::HooksConfig;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Run matching shell hooks for lifecycle events (`PreToolUse`, `PostToolUse`).
/// Returns `Err(reason)` if a hook exits with code 2 (Claude Code block convention).
pub async fn run_hooks(
    hooks: &HooksConfig,
    event: &str,
    tool_name: &str,
    input: &Value,
) -> Result<(), String> {
    let Some(matchers) = hooks.get(event) else {
        return Ok(());
    };
    let payload = json!({
        "hook_event_name": event,
        "tool_name": tool_name,
        "tool_input": input,
    })
    .to_string();

    for m in matchers {
        if let Some(pat) = m.matcher.as_deref()
            && !pat.is_empty()
            && pat != "*"
            && !pat
                .split('|')
                .any(|p| p.trim().eq_ignore_ascii_case(tool_name))
        {
            continue;
        }
        for cmd in &m.hooks {
            if cmd.hook_type != "command" {
                continue;
            }
            let timeout = Duration::from_secs(cmd.timeout.unwrap_or(30));
            let mut child = match Command::new("sh")
                .arg("-c")
                .arg(&cmd.command)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(_) => continue,
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(payload.as_bytes()).await;
            }
            if let Ok(Ok(out)) = tokio::time::timeout(timeout, child.wait_with_output()).await
                && out.status.code() == Some(2)
            {
                let reason = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if reason.is_empty() {
                    format!("blocked by {event} hook: {}", cmd.command)
                } else {
                    reason
                });
            }
        }
    }
    Ok(())
}
