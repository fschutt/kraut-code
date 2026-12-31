//! Subagent and session freeze/resume store backed by `~/.kraut/frozen/<id>.json`.
//!
//! Snapshots are written atomically via a temporary file and rename, with strict ID sanitization
//! rejecting path traversal (`..`, `/`, `\`) and any characters outside `[A-Za-z0-9_-]`.
//! On Linux, [`try_cgroup_freeze`] optionally toggles `cgroup.freeze` via pure safe `std::fs::write`.

use crate::types::Message;
use chrono::{DateTime, Utc};
use kraut_config::EffortLevel;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_SNAPSHOT_ID_LEN: usize = 96;

/// Persisted snapshot of a frozen session or subagent stored in `~/.kraut/frozen/<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrozenSnapshot {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub cwd: PathBuf,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<EffortLevel>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_root: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    pub frozen_at: DateTime<Utc>,
}

/// Manages frozen session and subagent snapshots in `~/.kraut/frozen/`.
#[derive(Debug, Clone)]
pub struct FrozenManager {
    dir: PathBuf,
}

impl Default for FrozenManager {
    fn default() -> Self {
        Self::new()
    }
}

impl FrozenManager {
    /// Creates a manager storing snapshots under `~/.kraut/frozen/`.
    pub fn new() -> Self {
        let dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".kraut")
            .join("frozen");
        Self { dir }
    }

    /// Creates a manager backed by an explicit directory (useful for tests).
    pub fn with_dir(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Returns the storage directory used by this manager.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Atomically persists `snapshot` to `<dir>/<sanitized-id>.json`.
    pub fn save(&self, snapshot: &FrozenSnapshot) -> Result<PathBuf, String> {
        let safe_id = sanitize_snapshot_id(&snapshot.id)?;
        fs::create_dir_all(&self.dir).map_err(|e| {
            format!(
                "failed to create frozen directory '{}': {e}",
                self.dir.display()
            )
        })?;
        let final_path = self.snapshot_path(&safe_id)?;
        let tmp_path = self
            .dir
            .join(format!("{safe_id}.json.tmp.{}", std::process::id()));
        let json = serde_json::to_string_pretty(snapshot)
            .map_err(|e| format!("failed to serialize frozen snapshot '{safe_id}': {e}"))?;
        fs::write(&tmp_path, json).map_err(|e| {
            format!(
                "failed to write temporary snapshot '{}': {e}",
                tmp_path.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
        }
        if let Err(e) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "failed to finalize frozen snapshot '{}': {e}",
                final_path.display()
            ));
        }
        Ok(final_path)
    }

    /// Lists all frozen snapshots, sorted newest-first by `frozen_at`.
    pub fn list(&self) -> Vec<FrozenSnapshot> {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut snapshots = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(snapshot) = serde_json::from_str::<FrozenSnapshot>(&raw) else {
                continue;
            };
            snapshots.push(snapshot);
        }
        snapshots.sort_by(|a, b| b.frozen_at.cmp(&a.frozen_at).then_with(|| a.id.cmp(&b.id)));
        snapshots
    }

    /// Lists frozen snapshots whose `cwd` matches the given working directory.
    pub fn list_for_cwd(&self, cwd: &Path) -> Vec<FrozenSnapshot> {
        let target = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
        self.list()
            .into_iter()
            .filter(|snap| {
                let snap_cwd = snap.cwd.canonicalize().unwrap_or_else(|_| snap.cwd.clone());
                snap_cwd == target
            })
            .collect()
    }

    /// Finds a frozen snapshot by exact ID, exact label (case-insensitive), ID prefix, or label substring.
    pub fn find(&self, id_or_label: &str) -> Option<FrozenSnapshot> {
        let needle = id_or_label.trim();
        if needle.is_empty() {
            return None;
        }
        let needle_lower = needle.to_ascii_lowercase();
        let all = self.list();

        if let Some(exact_id) = all.iter().find(|s| s.id == needle) {
            return Some(exact_id.clone());
        }
        if let Some(exact_label) = all.iter().find(|s| {
            s.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(needle))
        }) {
            return Some(exact_label.clone());
        }
        if let Some(prefix_id) = all
            .iter()
            .find(|s| s.id.to_ascii_lowercase().starts_with(&needle_lower))
        {
            return Some(prefix_id.clone());
        }
        all.into_iter().find(|s| {
            s.label
                .as_deref()
                .is_some_and(|l| l.to_ascii_lowercase().contains(&needle_lower))
        })
    }

    /// Loads the snapshot matching `id`, updates any supplied provider/model/effort fields,
    /// and saves the updated snapshot atomically.
    pub fn tune_model_effort(
        &self,
        id: &str,
        provider_id: Option<String>,
        model: Option<String>,
        effort: Option<EffortLevel>,
    ) -> Result<FrozenSnapshot, String> {
        let mut snapshot = self
            .find(id)
            .ok_or_else(|| format!("no frozen snapshot matching '{id}'"))?;
        if let Some(p) = provider_id {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                snapshot.provider_id = Some(trimmed.to_string());
            }
        }
        if let Some(m) = model {
            let trimmed = m.trim();
            if !trimmed.is_empty() {
                snapshot.model = Some(trimmed.to_string());
            }
        }
        if let Some(e) = effort {
            snapshot.effort = Some(e);
        }
        self.save(&snapshot)?;
        Ok(snapshot)
    }

    /// Removes the frozen snapshot matching `id`.
    ///
    /// Rejects path-traversal characters immediately before touching the filesystem.
    pub fn remove(&self, id: &str) -> Result<FrozenSnapshot, String> {
        let trimmed = id.trim();
        let safe_id = sanitize_snapshot_id(trimmed)?;
        let exact_path = self.snapshot_path(&safe_id)?;
        if exact_path.is_file() {
            let raw = fs::read_to_string(&exact_path).map_err(|e| {
                format!(
                    "failed to read frozen snapshot '{}': {e}",
                    exact_path.display()
                )
            })?;
            let snapshot: FrozenSnapshot = serde_json::from_str(&raw).map_err(|e| {
                format!(
                    "failed to parse frozen snapshot '{}': {e}",
                    exact_path.display()
                )
            })?;
            fs::remove_file(&exact_path).map_err(|e| {
                format!(
                    "failed to remove frozen snapshot '{}': {e}",
                    exact_path.display()
                )
            })?;
            return Ok(snapshot);
        }

        let matched = self
            .find(trimmed)
            .ok_or_else(|| format!("no frozen snapshot matching '{trimmed}'"))?;
        let matched_id = sanitize_snapshot_id(&matched.id)?;
        let matched_path = self.snapshot_path(&matched_id)?;
        fs::remove_file(&matched_path).map_err(|e| {
            format!(
                "failed to remove frozen snapshot '{}': {e}",
                matched_path.display()
            )
        })?;
        Ok(matched)
    }

    fn snapshot_path(&self, safe_id: &str) -> Result<PathBuf, String> {
        let path = self.dir.join(format!("{safe_id}.json"));
        if path.parent() != Some(self.dir.as_path()) {
            return Err(format!("snapshot path escapes frozen directory: {safe_id}"));
        }
        Ok(path)
    }
}

fn sanitize_snapshot_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err("frozen snapshot id must not be empty".to_string());
    }
    if id.len() > MAX_SNAPSHOT_ID_LEN {
        return Err(format!(
            "frozen snapshot id exceeds maximum length ({MAX_SNAPSHOT_ID_LEN})"
        ));
    }
    if id.contains("..") || id.contains('/') || id.contains('\\') || id.contains('\0') {
        return Err(format!("invalid frozen snapshot id '{raw}'"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "invalid frozen snapshot id '{raw}' (allowed: ASCII letters, digits, '-', '_')"
        ));
    }
    Ok(id.to_string())
}

/// Freeze or thaw a Linux cgroup v2 scope by writing `"1"` or `"0"` to `<scope_dir>/cgroup.freeze`.
#[cfg(target_os = "linux")]
pub fn try_cgroup_freeze(scope_dir: &Path, freeze: bool) -> Result<(), String> {
    let freeze_file = scope_dir.join("cgroup.freeze");
    let value = if freeze { "1" } else { "0" };
    std::fs::write(&freeze_file, value).map_err(|e| {
        format!(
            "failed to {} cgroup {}: {e}",
            if freeze { "freeze" } else { "thaw" },
            freeze_file.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;
    use chrono::Duration;

    fn sample_snapshot(
        id: &str,
        label: Option<&str>,
        cwd: PathBuf,
        offset_secs: i64,
    ) -> FrozenSnapshot {
        FrozenSnapshot {
            id: id.to_string(),
            label: label.map(str::to_string),
            cwd,
            session_id: format!("sess-{id}"),
            parent_session_id: Some("parent-1".to_string()),
            provider_id: Some("anthropic".to_string()),
            model: Some("claude-sonnet-4-6".to_string()),
            effort: Some(EffortLevel::High),
            messages: vec![Message::user_text("pause here")],
            pending_prompt: Some("continue refactoring".to_string()),
            bg_id: None,
            worktree: None,
            overlay_root: None,
            pause_reason: None,
            reset_at: None,
            elapsed_secs: None,
            status: None,
            frozen_at: Utc::now() + Duration::seconds(offset_secs),
        }
    }

    #[test]
    fn save_list_find_remove_roundtrip() {
        let base = std::env::temp_dir().join(format!("kraut-freeze-test-{}", uuid::Uuid::new_v4()));
        let dir = base.join("frozen");
        let cwd_a = base.join("proj-a");
        let cwd_b = base.join("proj-b");
        fs::create_dir_all(&cwd_a).unwrap();
        fs::create_dir_all(&cwd_b).unwrap();

        let mgr = FrozenManager::with_dir(dir.clone());
        let first = sample_snapshot("snap-01", Some("Auth refactor"), cwd_a.clone(), 0);
        let second = sample_snapshot("snap-02", Some("Docs update"), cwd_b, 10);

        let p1 = mgr.save(&first).expect("save first");
        assert!(p1.is_file());
        assert!(
            !dir.join(format!("snap-01.json.tmp.{}", std::process::id()))
                .exists()
        );
        mgr.save(&second).expect("save second");

        let listed = mgr.list();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "snap-02");
        assert_eq!(listed[1].id, "snap-01");

        let for_a = mgr.list_for_cwd(&cwd_a);
        assert_eq!(for_a.len(), 1);
        assert_eq!(for_a[0].id, "snap-01");

        assert_eq!(
            mgr.find("snap-01").map(|s| s.session_id),
            Some("sess-snap-01".into())
        );
        assert_eq!(
            mgr.find("auth refactor").map(|s| s.id),
            Some("snap-01".into())
        );
        assert_eq!(mgr.find("snap-02").map(|s| s.id), Some("snap-02".into()));
        assert_eq!(mgr.find("docs").map(|s| s.id), Some("snap-02".into()));
        assert!(mgr.find("missing").is_none());

        let removed = mgr.remove("snap-01").expect("remove first");
        assert_eq!(removed.id, "snap-01");
        assert_eq!(mgr.list().len(), 1);
        assert!(mgr.remove("snap-01").is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_path_traversal_ids() {
        let base = std::env::temp_dir().join(format!("kraut-freeze-sec-{}", uuid::Uuid::new_v4()));
        let mgr = FrozenManager::with_dir(base.join("frozen"));

        for bad in [
            "",
            "   ",
            ".",
            "..",
            "../escape",
            "sub/id",
            "sub\\id",
            "foo.bar",
            "a\0b",
        ] {
            let snap = sample_snapshot(bad, None, base.clone(), 0);
            assert!(mgr.save(&snap).is_err(), "save should reject {bad:?}");
            assert!(mgr.remove(bad).is_err(), "remove should reject {bad:?}");
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn tune_model_effort_updates_and_persists() {
        let base = std::env::temp_dir().join(format!("kraut-freeze-tune-{}", uuid::Uuid::new_v4()));
        let mgr = FrozenManager::with_dir(base.join("frozen"));

        let mut snap = sample_snapshot("snap-tune", Some("Rate limited"), base.clone(), 0);
        snap.pause_reason = Some("rate_limit: HTTP 429".to_string());
        snap.reset_at = Some("Jan 6, 2027 at 2pm".to_string());
        snap.elapsed_secs = Some(142);
        snap.status = Some("rate_limited".to_string());
        mgr.save(&snap).expect("save snapshot");

        let updated = mgr
            .tune_model_effort(
                "snap-tune",
                Some("openai".to_string()),
                Some("gpt-5".to_string()),
                Some(EffortLevel::Low),
            )
            .expect("tune snapshot");

        assert_eq!(updated.provider_id.as_deref(), Some("openai"));
        assert_eq!(updated.model.as_deref(), Some("gpt-5"));
        assert_eq!(updated.effort, Some(EffortLevel::Low));
        assert_eq!(
            updated.pause_reason.as_deref(),
            Some("rate_limit: HTTP 429")
        );
        assert_eq!(updated.reset_at.as_deref(), Some("Jan 6, 2027 at 2pm"));
        assert_eq!(updated.elapsed_secs, Some(142));
        assert_eq!(updated.status.as_deref(), Some("rate_limited"));

        let reloaded = mgr.find("snap-tune").expect("reload tuned snapshot");
        assert_eq!(reloaded.provider_id.as_deref(), Some("openai"));
        assert_eq!(reloaded.model.as_deref(), Some("gpt-5"));
        assert_eq!(reloaded.effort, Some(EffortLevel::Low));

        // Partial update with empty strings leaves existing values intact.
        let partial = mgr
            .tune_model_effort(
                "snap-tune",
                Some("   ".to_string()),
                None,
                Some(EffortLevel::Max),
            )
            .expect("partial tune");
        assert_eq!(partial.provider_id.as_deref(), Some("openai"));
        assert_eq!(partial.model.as_deref(), Some("gpt-5"));
        assert_eq!(partial.effort, Some(EffortLevel::Max));

        assert!(mgr.tune_model_effort("missing", None, None, None).is_err());

        // Legacy JSON without pause metadata still deserializes cleanly.
        let legacy_json = serde_json::json!({
            "id": "legacy-1",
            "cwd": base,
            "session_id": "sess-legacy",
            "frozen_at": Utc::now(),
        });
        let legacy: FrozenSnapshot =
            serde_json::from_value(legacy_json).expect("deserialize legacy snapshot");
        assert!(legacy.pause_reason.is_none());
        assert!(legacy.reset_at.is_none());
        assert!(legacy.elapsed_secs.is_none());
        assert!(legacy.status.is_none());

        let _ = fs::remove_dir_all(&base);
    }
}
