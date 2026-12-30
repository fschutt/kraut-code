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

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub session_id: String,
    pub path: PathBuf,
    pub updated: DateTime<Utc>,
    pub message_count: usize,
    pub preview: String,
}

/// Persists sessions in `~/.claude/projects/<encoded-cwd>/<session-id>.jsonl`
/// so sessions are directly compatible with Claude Code and `mini-cc`.
pub struct SessionStore {
    pub session_id: String,
    pub cwd: PathBuf,
    pub path: PathBuf,
    enabled: bool,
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
            if entries.is_empty() {
                continue;
            }
            let session_id = entries[0].session_id.clone();
            let updated = entries.last().map(|e| e.timestamp).unwrap_or_else(Utc::now);
            let preview = entries[0]
                .message
                .text()
                .chars()
                .take(80)
                .collect::<String>()
                .replace('\n', " ");
            out.push(SessionSummary {
                session_id,
                path: p,
                updated,
                message_count: entries.len(),
                preview,
            });
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        out
    }

    pub fn latest_for_cwd(cwd: &Path) -> Option<SessionSummary> {
        Self::list_for_cwd(cwd).into_iter().next()
    }
}

pub fn project_dir(cwd: &Path) -> PathBuf {
    let encoded = cwd
        .display()
        .to_string()
        .replace(['/', '\\', ':'], "-");
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude")
        .join("projects")
        .join(encoded)
}
