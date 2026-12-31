use crate::types::Message;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEntry {
    pub timestamp: DateTime<Utc>,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub message: Message,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub session_id: String,
    pub path: PathBuf,
    pub updated: DateTime<Utc>,
    pub message_count: usize,
    pub preview: String,
    pub title: Option<String>,
}

/// Persists sessions in `~/.claude/projects/<encoded-cwd>/<session-id>.jsonl`
/// so sessions are directly compatible with Claude Code and `mini-cc`.
pub struct SessionStore {
    pub session_id: String,
    pub cwd: PathBuf,
    pub path: PathBuf,
    enabled: bool,
}

fn meta_path_for(session_jsonl: &Path) -> PathBuf {
    session_jsonl.with_extension("meta.json")
}

fn read_meta(session_jsonl: &Path) -> SessionMeta {
    let mp = meta_path_for(session_jsonl);
    std::fs::read_to_string(mp)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_meta(session_jsonl: &Path, meta: &SessionMeta) -> std::io::Result<()> {
    if let Some(parent) = session_jsonl.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(meta)?;
    std::fs::write(meta_path_for(session_jsonl), body)
}

fn extract_jsonl_custom_title(text: &str) -> Option<String> {
    text.lines().rev().find_map(|line| {
        if !line.contains("custom-title") {
            return None;
        }
        let val: serde_json::Value = serde_json::from_str(line).ok()?;
        (val.get("type").and_then(|v| v.as_str()) == Some("custom-title"))
            .then(|| {
                val.get("customTitle")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .flatten()
    })
}

impl SessionStore {
    pub fn new(cwd: &Path, session_id: Option<String>, enabled: bool) -> Self {
        let id = session_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let dir = project_dir(cwd);
        let path = dir.join(format!("{id}.jsonl"));
        Self {
            session_id: id,
            cwd: cwd.to_path_buf(),
            path,
            enabled,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn has_persisted_data(&self) -> bool {
        self.enabled && self.path.is_file()
    }

    pub fn title(&self) -> Option<String> {
        let meta = read_meta(&self.path);
        if meta.title.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            return meta.title;
        }
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| extract_jsonl_custom_title(&t))
    }

    pub fn set_title(&self, title: &str) -> std::io::Result<()> {
        let cleaned = title.trim();
        if !self.enabled {
            return Ok(());
        }
        let mut meta = read_meta(&self.path);
        meta.title = if cleaned.is_empty() {
            None
        } else {
            Some(cleaned.to_string())
        };
        write_meta(&self.path, &meta)
    }

    /// Fork the current conversation into a new session ID, copying `messages` and linking `parent_session_id`.
    pub fn fork_into(
        &self,
        new_id: Option<String>,
        model: Option<&str>,
        messages: &[Message],
    ) -> std::io::Result<SessionStore> {
        let forked = SessionStore::new(&self.cwd, new_id, self.enabled);
        if self.enabled {
            let meta = SessionMeta {
                title: self.title().map(|t| format!("{t} (fork)")),
                parent_session_id: Some(self.session_id.clone()),
            };
            write_meta(&forked.path, &meta)?;
            for msg in messages {
                forked.append(model, msg)?;
            }
        }
        Ok(forked)
    }

    /// Export the conversation transcript as readable Markdown.
    pub fn export_markdown(&self, messages: &[Message], dest: &Path) -> std::io::Result<usize> {
        let mut out = String::new();
        let heading = self
            .title()
            .unwrap_or_else(|| format!("Session {}", self.session_id));
        out.push_str(&format!("# {heading}\n\n"));
        out.push_str(&format!("- **Session ID:** `{}`\n", self.session_id));
        out.push_str(&format!("- **Directory:** `{}`\n", self.cwd.display()));
        out.push_str(&format!("- **Messages:** {}\n\n---\n\n", messages.len()));
        for msg in messages {
            let role = match msg.role {
                crate::types::Role::User => "User",
                crate::types::Role::Assistant => "Assistant",
            };
            let text = msg.text();
            if text.trim().is_empty() {
                continue;
            }
            out.push_str(&format!("## {role}\n\n{}\n\n", text.trim()));
        }
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let len = out.len();
        std::fs::write(dest, out)?;
        Ok(len)
    }

    pub fn append(&self, model: Option<&str>, message: &Message) -> std::io::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let entry = SessionEntry {
            timestamp: Utc::now(),
            session_id: self.session_id.clone(),
            cwd: self.cwd.display().to_string(),
            model: model.map(str::to_string),
            message: message.clone(),
        };
        let mut line = serde_json::to_string(&entry)?;
        line.push('\n');
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())
    }

    pub fn load_messages(&self) -> Vec<Message> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|l| serde_json::from_str::<SessionEntry>(l).ok())
            .map(|e| e.message)
            .collect()
    }

    pub fn list_for_cwd(cwd: &Path) -> Vec<SessionSummary> {
        let dir = project_dir(cwd);
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let entries: Vec<SessionEntry> = text
                .lines()
                .filter_map(|l| serde_json::from_str::<SessionEntry>(l).ok())
                .collect();
            let Some(first) = entries.first() else {
                continue;
            };
            let session_id = first.session_id.clone();
            let updated = entries.last().map(|e| e.timestamp).unwrap_or_else(Utc::now);
            let preview = first
                .message
                .text()
                .chars()
                .take(80)
                .collect::<String>()
                .replace('\n', " ");
            let meta = read_meta(&p);
            let title = meta.title.or_else(|| extract_jsonl_custom_title(&text));
            out.push(SessionSummary {
                session_id,
                path: p,
                updated,
                message_count: entries.len(),
                preview,
                title,
            });
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.updated));
        out
    }

    /// Find a session by exact ID, ID prefix, or case-insensitive custom title.
    pub fn find_for_cwd(cwd: &Path, id_or_name: &str) -> Option<SessionSummary> {
        let needle = id_or_name.trim();
        if needle.is_empty() {
            return None;
        }
        let lower = needle.to_ascii_lowercase();
        let all = Self::list_for_cwd(cwd);
        all.iter()
            .find(|s| s.session_id == needle)
            .or_else(|| {
                all.iter().find(|s| {
                    s.title
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(needle))
                })
            })
            .or_else(|| {
                all.iter()
                    .find(|s| s.session_id.to_ascii_lowercase().starts_with(&lower))
            })
            .cloned()
    }

    pub fn latest_for_cwd(cwd: &Path) -> Option<SessionSummary> {
        Self::list_for_cwd(cwd).into_iter().next()
    }
}

pub fn project_dir(cwd: &Path) -> PathBuf {
    let encoded = cwd.display().to_string().replace(['/', '\\', ':'], "-");
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude")
        .join("projects")
        .join(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_rename_fork_and_export_markdown_work() {
        let tmp = std::env::temp_dir().join(format!("kraut-sess-mgmt-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let store = SessionStore {
            session_id: "56f6b4e4-9d70-4787-b385-b4c16d997325".into(),
            cwd: tmp.clone(),
            path: tmp.join("56f6b4e4-9d70-4787-b385-b4c16d997325.jsonl"),
            enabled: true,
        };
        let msgs = vec![
            Message::user_text("Refactor auth flow"),
            Message {
                role: crate::types::Role::Assistant,
                content: vec![crate::types::ContentBlock::Text {
                    text: "Done refactoring auth.".into(),
                }],
            },
        ];
        for m in &msgs {
            store.append(Some("sonnet"), m).unwrap();
        }
        store.set_title("auth-refactor").unwrap();
        assert_eq!(store.title().as_deref(), Some("auth-refactor"));

        let forked = store
            .fork_into(Some("forked-id".into()), Some("sonnet"), &msgs)
            .unwrap();
        assert_eq!(forked.title().as_deref(), Some("auth-refactor (fork)"));
        let fork_meta = read_meta(&forked.path);
        assert_eq!(
            fork_meta.parent_session_id.as_deref(),
            Some("56f6b4e4-9d70-4787-b385-b4c16d997325")
        );

        let md_path = tmp.join("export.md");
        let bytes = store.export_markdown(&msgs, &md_path).unwrap();
        assert!(bytes > 0);
        let md = std::fs::read_to_string(&md_path).unwrap();
        assert!(md.contains("# auth-refactor"));
        assert!(md.contains("56f6b4e4-9d70-4787-b385-b4c16d997325"));
        assert!(md.contains("## User"));
        assert!(md.contains("Refactor auth flow"));
        assert!(md.contains("## Assistant"));

        assert_eq!(
            extract_jsonl_custom_title(r#"{"type":"custom-title","customTitle":"from-claude"}"#)
                .as_deref(),
            Some("from-claude")
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
