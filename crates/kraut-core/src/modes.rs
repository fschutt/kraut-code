use crate::types::{ContentBlock, Message, Role};
use kraut_config::{EffortLevel, PermissionMode};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Cycles permission modes in Claude Code's Shift+Tab order:
/// `Manual -> AcceptEdits -> Plan -> Auto -> BypassPermissions -> DontAsk -> Manual`.
///
/// When `restricted` is true, `BypassPermissions` is skipped.
pub fn next_permission_mode(current: PermissionMode, restricted: bool) -> PermissionMode {
    match current {
        PermissionMode::Manual => PermissionMode::AcceptEdits,
        PermissionMode::AcceptEdits => PermissionMode::Plan,
        PermissionMode::Plan => PermissionMode::Auto,
        PermissionMode::Auto => {
            if restricted {
                PermissionMode::DontAsk
            } else {
                PermissionMode::BypassPermissions
            }
        }
        PermissionMode::BypassPermissions => PermissionMode::DontAsk,
        PermissionMode::DontAsk => PermissionMode::Manual,
    }
}

/// Human-readable status-line label for a permission mode.
pub fn permission_mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::BypassPermissions => "bypass permissions on",
        PermissionMode::AcceptEdits => "accept edits on",
        PermissionMode::Plan => "plan mode on",
        PermissionMode::Auto => "auto mode on",
        PermissionMode::Manual => "manual approval",
        PermissionMode::DontAsk => "don't ask mode",
    }
}

/// Compact indicator glyph for a permission mode.
pub fn permission_mode_glyph(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::BypassPermissions => "⏵⏵",
        PermissionMode::AcceptEdits => "⏵⏵",
        PermissionMode::Plan => "⏸",
        PermissionMode::Auto => "✦",
        PermissionMode::Manual => "?",
        PermissionMode::DontAsk => "⊘",
    }
}

/// Cycles reasoning effort levels: `Low -> Medium -> High -> XHigh -> Max -> Low`.
pub fn next_effort_level(current: EffortLevel) -> EffortLevel {
    match current {
        EffortLevel::Low => EffortLevel::Medium,
        EffortLevel::Medium => EffortLevel::High,
        EffortLevel::High => EffortLevel::XHigh,
        EffortLevel::XHigh => EffortLevel::Max,
        EffortLevel::Max => EffortLevel::Low,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingMode {
    Enabled,
    #[default]
    Adaptive,
    Disabled,
}

impl fmt::Display for ThinkingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Enabled => f.write_str("enabled"),
            Self::Adaptive => f.write_str("adaptive"),
            Self::Disabled => f.write_str("disabled"),
        }
    }
}

impl FromStr for ThinkingMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "enabled" | "on" => Ok(Self::Enabled),
            "adaptive" | "auto" => Ok(Self::Adaptive),
            "disabled" | "off" => Ok(Self::Disabled),
            other => Err(format!(
                "invalid thinking mode '{other}' (expected: enabled, adaptive, disabled)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingDisplay {
    #[default]
    Summarized,
    Omitted,
    Highlights,
}

impl fmt::Display for ThinkingDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Summarized => f.write_str("summarized"),
            Self::Omitted => f.write_str("omitted"),
            Self::Highlights => f.write_str("highlights"),
        }
    }
}

impl FromStr for ThinkingDisplay {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "summarized" | "summary" => Ok(Self::Summarized),
            "omitted" | "hidden" | "off" => Ok(Self::Omitted),
            "highlights" | "highlight" => Ok(Self::Highlights),
            other => Err(format!(
                "invalid thinking display '{other}' (expected: summarized, omitted, highlights)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProactivityMode {
    Ask,
    #[default]
    Default,
    Proactive,
}

impl fmt::Display for ProactivityMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ask => f.write_str("ask"),
            Self::Default => f.write_str("default"),
            Self::Proactive => f.write_str("proactive"),
        }
    }
}

impl FromStr for ProactivityMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ask" => Ok(Self::Ask),
            "default" | "normal" => Ok(Self::Default),
            "proactive" | "loop" => Ok(Self::Proactive),
            other => Err(format!(
                "invalid proactivity mode '{other}' (expected: ask, default, proactive)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputStyle {
    #[default]
    Default,
    Concise,
    Explanatory,
    Learning,
}

impl fmt::Display for OutputStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::Concise => f.write_str("concise"),
            Self::Explanatory => f.write_str("explanatory"),
            Self::Learning => f.write_str("learning"),
        }
    }
}

impl FromStr for OutputStyle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "default" | "normal" => Ok(Self::Default),
            "concise" | "terse" | "short" => Ok(Self::Concise),
            "explanatory" | "detailed" => Ok(Self::Explanatory),
            "learning" | "teaching" => Ok(Self::Learning),
            other => Err(format!(
                "invalid output style '{other}' (expected: default, concise, explanatory, learning)"
            )),
        }
    }
}

/// Token and percentage breakdown of the current context window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextBreakdown {
    pub context_window_tokens: u64,
    pub system_prompt_tokens: u64,
    pub context_files_tokens: u64,
    pub user_message_tokens: u64,
    pub assistant_message_tokens: u64,
    pub thinking_tokens: u64,
    pub tool_tokens: u64,
    pub used_tokens: u64,
    pub free_tokens: u64,
    pub system_prompt_pct: f32,
    pub context_files_pct: f32,
    pub user_message_pct: f32,
    pub assistant_message_pct: f32,
    pub thinking_pct: f32,
    pub tool_pct: f32,
    pub used_pct: f32,
    pub free_pct: f32,
}

fn estimate_tokens_str(s: &str) -> u64 {
    let chars = s.chars().count();
    chars.div_ceil(4) as u64
}

fn estimate_tokens_bytes(bytes: usize) -> u64 {
    bytes.div_ceil(4) as u64
}

fn pct(part: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (part as f64 / total as f64 * 100.0) as f32
    }
}

/// Estimates context window consumption (~chars / 4) across prompt categories.
pub fn compute_context_breakdown(
    system_prompt: &str,
    context_files_bytes: usize,
    messages: &[Message],
    context_window_tokens: u64,
) -> ContextBreakdown {
    let system_prompt_tokens = estimate_tokens_str(system_prompt);
    let context_files_tokens = estimate_tokens_bytes(context_files_bytes);

    let mut user_message_tokens = 0u64;
    let mut assistant_message_tokens = 0u64;
    let mut thinking_tokens = 0u64;
    let mut tool_tokens = 0u64;

    for msg in messages {
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    let tokens = estimate_tokens_str(text);
                    match msg.role {
                        Role::User => user_message_tokens += tokens,
                        Role::Assistant => assistant_message_tokens += tokens,
                    }
                }
                ContentBlock::Thinking { thinking, .. } => {
                    thinking_tokens += estimate_tokens_str(thinking);
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    let serialized = input.to_string();
                    tool_tokens += estimate_tokens_str(name) + estimate_tokens_str(&serialized);
                }
                ContentBlock::ToolResult { content, .. } => {
                    tool_tokens += estimate_tokens_str(content);
                }
            }
        }
    }

    let used_tokens = system_prompt_tokens
        + context_files_tokens
        + user_message_tokens
        + assistant_message_tokens
        + thinking_tokens
        + tool_tokens;
    let free_tokens = context_window_tokens.saturating_sub(used_tokens);

    ContextBreakdown {
        context_window_tokens,
        system_prompt_tokens,
        context_files_tokens,
        user_message_tokens,
        assistant_message_tokens,
        thinking_tokens,
        tool_tokens,
        used_tokens,
        free_tokens,
        system_prompt_pct: pct(system_prompt_tokens, context_window_tokens),
        context_files_pct: pct(context_files_tokens, context_window_tokens),
        user_message_pct: pct(user_message_tokens, context_window_tokens),
        assistant_message_pct: pct(assistant_message_tokens, context_window_tokens),
        thinking_pct: pct(thinking_tokens, context_window_tokens),
        tool_pct: pct(tool_tokens, context_window_tokens),
        used_pct: pct(used_tokens, context_window_tokens),
        free_pct: pct(free_tokens, context_window_tokens),
    }
}

/// Compacts older messages into a single structured summary `Message` while
/// preserving the `keep_recent` most recent messages verbatim.
///
/// Returns `(compacted_messages, compacted_count)`.
pub fn compact_messages_summary(messages: &[Message], keep_recent: usize) -> (Vec<Message>, usize) {
    if messages.len() <= keep_recent {
        return (messages.to_vec(), 0);
    }

    let split = messages.len() - keep_recent;
    let older = &messages[..split];
    let recent = &messages[split..];

    let mut user_prompts = Vec::new();
    let mut tool_names = Vec::new();
    let mut assistant_notes = Vec::new();
    let mut error_count = 0usize;

    for msg in older {
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    let snippet = truncate_single_line(text, 120);
                    if snippet.is_empty() {
                        continue;
                    }
                    match msg.role {
                        Role::User if user_prompts.len() < 12 => user_prompts.push(snippet),
                        Role::Assistant if assistant_notes.len() < 8 => {
                            assistant_notes.push(snippet)
                        }
                        _ => {}
                    }
                }
                ContentBlock::ToolUse { name, .. } => {
                    if !tool_names.contains(name) {
                        tool_names.push(name.clone());
                    }
                }
                ContentBlock::ToolResult { is_error, .. } => {
                    if *is_error {
                        error_count += 1;
                    }
                }
                ContentBlock::Thinking { .. } => {}
            }
        }
    }

    let mut summary = String::new();
    summary.push_str(&format!(
        "[Compacted conversation summary: {split} earlier message(s) summarized]\n"
    ));
    if !user_prompts.is_empty() {
        summary.push_str("\nUser requests:\n");
        for p in &user_prompts {
            summary.push_str(&format!("- {p}\n"));
        }
    }
    if !tool_names.is_empty() {
        summary.push_str(&format!("\nTools used: {}\n", tool_names.join(", ")));
    }
    if error_count > 0 {
        summary.push_str(&format!("Tool errors encountered: {error_count}\n"));
    }
    if !assistant_notes.is_empty() {
        summary.push_str("\nAssistant notes:\n");
        for n in &assistant_notes {
            summary.push_str(&format!("- {n}\n"));
        }
    }

    let mut result = Vec::with_capacity(recent.len() + 1);
    result.push(Message::user_text(summary.trim_end().to_string()));
    result.extend(recent.iter().cloned());
    (result, split)
}

fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max_chars {
        single
    } else {
        let mut s: String = single.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn permission_mode_cycle_unrestricted_and_restricted() {
        assert_eq!(
            next_permission_mode(PermissionMode::Manual, false),
            PermissionMode::AcceptEdits
        );
        assert_eq!(
            next_permission_mode(PermissionMode::AcceptEdits, false),
            PermissionMode::Plan
        );
        assert_eq!(
            next_permission_mode(PermissionMode::Plan, false),
            PermissionMode::Auto
        );
        assert_eq!(
            next_permission_mode(PermissionMode::Auto, false),
            PermissionMode::BypassPermissions
        );
        assert_eq!(
            next_permission_mode(PermissionMode::BypassPermissions, false),
            PermissionMode::DontAsk
        );
        assert_eq!(
            next_permission_mode(PermissionMode::DontAsk, false),
            PermissionMode::Manual
        );

        // Restricted skips BypassPermissions
        assert_eq!(
            next_permission_mode(PermissionMode::Auto, true),
            PermissionMode::DontAsk
        );
    }

    #[test]
    fn labels_and_glyphs_are_populated() {
        assert_eq!(
            permission_mode_label(PermissionMode::BypassPermissions),
            "bypass permissions on"
        );
        assert_eq!(
            permission_mode_glyph(PermissionMode::BypassPermissions),
            "⏵⏵"
        );
        assert_eq!(permission_mode_glyph(PermissionMode::Plan), "⏸");
        assert_eq!(permission_mode_glyph(PermissionMode::Manual), "?");
        for mode in [
            PermissionMode::Manual,
            PermissionMode::AcceptEdits,
            PermissionMode::Plan,
            PermissionMode::Auto,
            PermissionMode::BypassPermissions,
            PermissionMode::DontAsk,
        ] {
            assert!(!permission_mode_label(mode).is_empty());
            assert!(!permission_mode_glyph(mode).is_empty());
        }
    }

    #[test]
    fn effort_level_cycles_full_ring() {
        assert_eq!(next_effort_level(EffortLevel::Low), EffortLevel::Medium);
        assert_eq!(next_effort_level(EffortLevel::Medium), EffortLevel::High);
        assert_eq!(next_effort_level(EffortLevel::High), EffortLevel::XHigh);
        assert_eq!(next_effort_level(EffortLevel::XHigh), EffortLevel::Max);
        assert_eq!(next_effort_level(EffortLevel::Max), EffortLevel::Low);
    }

    #[test]
    fn mode_enums_roundtrip_display_and_from_str() {
        for v in [
            ThinkingMode::Enabled,
            ThinkingMode::Adaptive,
            ThinkingMode::Disabled,
        ] {
            assert_eq!(v.to_string().parse::<ThinkingMode>().unwrap(), v);
        }
        for v in [
            ThinkingDisplay::Summarized,
            ThinkingDisplay::Omitted,
            ThinkingDisplay::Highlights,
        ] {
            assert_eq!(v.to_string().parse::<ThinkingDisplay>().unwrap(), v);
        }
        for v in [
            ProactivityMode::Ask,
            ProactivityMode::Default,
            ProactivityMode::Proactive,
        ] {
            assert_eq!(v.to_string().parse::<ProactivityMode>().unwrap(), v);
        }
        for v in [
            OutputStyle::Default,
            OutputStyle::Concise,
            OutputStyle::Explanatory,
            OutputStyle::Learning,
        ] {
            assert_eq!(v.to_string().parse::<OutputStyle>().unwrap(), v);
        }
        assert!("bogus".parse::<ThinkingMode>().is_err());
        assert!("bogus".parse::<ThinkingDisplay>().is_err());
        assert!("bogus".parse::<ProactivityMode>().is_err());
        assert!("bogus".parse::<OutputStyle>().is_err());
    }

    #[test]
    fn context_breakdown_accounts_for_all_categories() {
        let messages = vec![
            Message::user_text("12345678"), // 2 tokens
            Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::Thinking {
                        thinking: "123456789012".into(), // 3 tokens
                        signature: None,
                    },
                    ContentBlock::Text {
                        text: "abcd".into(), // 1 token
                    },
                    ContentBlock::ToolUse {
                        id: "t1".into(),
                        name: "Read".into(),   // 1 token
                        input: json!({"a":1}), // "{\"a\":1}" = 7 chars -> 2 tokens
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "t1".into(),
                    content: "12345678".into(), // 2 tokens
                    is_error: false,
                }],
            },
        ];

        let b = compute_context_breakdown("12345678", 16, &messages, 100);
        assert_eq!(b.system_prompt_tokens, 2);
        assert_eq!(b.context_files_tokens, 4);
        assert_eq!(b.user_message_tokens, 2);
        assert_eq!(b.assistant_message_tokens, 1);
        assert_eq!(b.thinking_tokens, 3);
        assert_eq!(b.tool_tokens, 5);
        assert_eq!(b.used_tokens, 17);
        assert_eq!(b.free_tokens, 83);
        assert!((b.used_pct - 17.0).abs() < 0.01);
        assert!((b.free_pct - 83.0).abs() < 0.01);
    }

    #[test]
    fn compact_messages_summary_preserves_recent_turns() {
        let messages = vec![
            Message::user_text("Please refactor auth.rs"),
            Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::ToolUse {
                        id: "1".into(),
                        name: "Edit".into(),
                        input: json!({"file_path": "auth.rs"}),
                    },
                    ContentBlock::Text {
                        text: "Refactored token validation".into(),
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "1".into(),
                    content: "ok".into(),
                    is_error: true,
                }],
            },
            Message::user_text("Recent user question"),
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::Text {
                    text: "Recent answer".into(),
                }],
            },
        ];

        let (compacted, count) = compact_messages_summary(&messages, 2);
        assert_eq!(count, 3);
        assert_eq!(compacted.len(), 3);
        let summary_text = compacted[0].text();
        assert!(summary_text.contains("3 earlier message(s)"));
        assert!(summary_text.contains("refactor auth.rs"));
        assert!(summary_text.contains("Edit"));
        assert!(summary_text.contains("Tool errors encountered: 1"));
        assert_eq!(compacted[1].text(), "Recent user question");
        assert_eq!(compacted[2].text(), "Recent answer");

        // No-op when messages <= keep_recent
        let (unchanged, zero) = compact_messages_summary(&messages, 10);
        assert_eq!(zero, 0);
        assert_eq!(unchanged.len(), messages.len());
    }
}
