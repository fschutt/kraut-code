use kraut_config::{PermissionMode, PermissionsConfig};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Ask,
    Deny,
}

pub struct PermissionEngine {
    mode: PermissionMode,
    allow_rules: Vec<String>,
    deny_rules: Vec<String>,
    ask_rules: Vec<String>,
    session_allows: HashSet<String>,
    restricted: bool,
}

impl PermissionEngine {
    pub fn new(
        mode: PermissionMode,
        config: &PermissionsConfig,
        cli_allow: &[String],
        cli_deny: &[String],
        restricted: bool,
    ) -> Self {
        let mut allow_rules = config.allow.clone();
        allow_rules.extend(cli_allow.iter().cloned());
        let mut deny_rules = config.deny.clone();
        deny_rules.extend(cli_deny.iter().cloned());
        Self {
            mode,
            allow_rules,
            deny_rules,
            ask_rules: config.ask.clone(),
            session_allows: HashSet::new(),
            restricted,
        }
    }

    pub fn allow_for_session(&mut self, tool_name: &str) {
        self.session_allows.insert(tool_name.to_string());
    }

    pub fn mode(&self) -> PermissionMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PermissionMode) {
        if self.restricted && mode == PermissionMode::BypassPermissions {
            return;
        }
        self.mode = mode;
    }

    pub fn evaluate(&self, tool_name: &str, input: &Value) -> PermissionDecision {
        // Explicit deny rules always win.
        if self
            .deny_rules
            .iter()
            .any(|r| rule_matches(r, tool_name, input))
        {
            return PermissionDecision::Deny;
        }

        // In restricted mode, bypassPermissions is disallowed.
        if self.mode == PermissionMode::BypassPermissions && !self.restricted {
            return PermissionDecision::Allow;
        }

        if self
            .ask_rules
            .iter()
            .any(|r| rule_matches(r, tool_name, input))
        {
            return match self.mode {
                PermissionMode::DontAsk => PermissionDecision::Deny,
                _ => PermissionDecision::Ask,
            };
        }

        if self.session_allows.contains(tool_name)
            || self
                .allow_rules
                .iter()
                .any(|r| rule_matches(r, tool_name, input))
        {
            return PermissionDecision::Allow;
        }

        // Read-only tools are safe in most modes.
        let is_read_only = matches!(tool_name, "Read" | "Glob" | "Grep");
        let is_edit = matches!(tool_name, "Edit" | "Write");

        match self.mode {
            PermissionMode::Plan => {
                if is_read_only {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Deny
                }
            }
            PermissionMode::AcceptEdits => {
                if is_read_only || is_edit {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Ask
                }
            }
            PermissionMode::Auto => {
                if is_read_only || is_edit {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Ask
                }
            }
            PermissionMode::DontAsk => {
                if is_read_only {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Deny
                }
            }
            PermissionMode::Manual | PermissionMode::BypassPermissions => {
                if is_read_only {
                    PermissionDecision::Allow
                } else {
                    PermissionDecision::Ask
                }
            }
        }
    }
}

/// Match Claude Code rule syntax like `Edit`, `Bash`, or `Bash(git *)`.
pub fn rule_matches(rule: &str, tool_name: &str, input: &Value) -> bool {
    let r = rule.trim();
    if let Some((prefix, rest)) = r.split_once('(')
        && let Some(pattern) = rest.strip_suffix(')')
    {
        if !prefix.trim().eq_ignore_ascii_case(tool_name) {
            return false;
        }
        let target = if tool_name.eq_ignore_ascii_case("Bash") {
            input.get("command").and_then(Value::as_str).unwrap_or("")
        } else {
            input
                .get("file_path")
                .and_then(Value::as_str)
                .or_else(|| input.get("path").and_then(Value::as_str))
                .unwrap_or("")
        };
        return wildcard_match(pattern.trim(), target.trim());
    }
    r.eq_ignore_ascii_case(tool_name)
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return text.starts_with(prefix);
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return text.ends_with(suffix);
    }
    text == pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bash_prefix_rules_match() {
        let input = serde_json::json!({"command": "git status --short"});
        assert!(rule_matches("Bash(git *)", "Bash", &input));
        assert!(!rule_matches("Bash(rm *)", "Bash", &input));
        assert!(rule_matches("Bash", "Bash", &input));
    }

    #[test]
    fn deny_overrides_allow() {
        let cfg = PermissionsConfig {
            allow: vec!["Bash".into()],
            deny: vec!["Bash(rm -rf *)".into()],
            ..Default::default()
        };
        let engine = PermissionEngine::new(PermissionMode::Auto, &cfg, &[], &[], false);
        assert_eq!(
            engine.evaluate("Bash", &serde_json::json!({"command": "rm -rf /"})),
            PermissionDecision::Deny
        );
        assert_eq!(
            engine.evaluate("Bash", &serde_json::json!({"command": "cargo test"})),
            PermissionDecision::Allow
        );
    }
}
