use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

/// Captured pre-write state of a single file within a turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSnapshot {
    pub path: PathBuf,
    pub existed: bool,
    pub content: Option<String>,
}

/// Snapshot of all file changes made during a single agent turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCheckpoint {
    pub id: String,
    pub turn_index: usize,
    pub prompt_preview: String,
    pub timestamp: DateTime<Utc>,
    pub snapshots: Vec<FileSnapshot>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PersistedCheckpoints {
    session_id: String,
    next_turn_index: usize,
    checkpoints: Vec<TurnCheckpoint>,
}

/// Records file snapshots before writes and supports rewinding edits across turns.
///
/// By default persists to `~/.kraut/checkpoints/<session-id>.json`.
#[derive(Debug, Clone)]
pub struct CheckpointManager {
    session_id: String,
    path: Option<PathBuf>,
    next_turn_index: usize,
    active_turn: Option<TurnCheckpoint>,
    checkpoints: Vec<TurnCheckpoint>,
}

impl CheckpointManager {
    /// Creates a manager persisted at `~/.kraut/checkpoints/<session-id>.json`.
    pub fn new(session_id: impl Into<String>) -> Self {
        let session_id = session_id.into();
        let path = dirs::home_dir().map(|h| {
            h.join(".kraut")
                .join("checkpoints")
                .join(format!("{session_id}.json"))
        });
        Self {
            session_id,
            path,
            next_turn_index: 1,
            active_turn: None,
            checkpoints: Vec::new(),
        }
    }

    /// Creates a manager persisting to an explicit file path.
    pub fn with_path(session_id: impl Into<String>, path: PathBuf) -> Self {
        Self {
            session_id: session_id.into(),
            path: Some(path),
            next_turn_index: 1,
            active_turn: None,
            checkpoints: Vec::new(),
        }
    }

    /// Creates an in-memory manager with no persistence path.
    pub fn in_memory(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            path: None,
            next_turn_index: 1,
            active_turn: None,
            checkpoints: Vec::new(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn active_turn(&self) -> Option<&TurnCheckpoint> {
        self.active_turn.as_ref()
    }

    /// Begins recording snapshots for a new turn.
    pub fn begin_turn(&mut self, id: impl Into<String>, prompt_preview: impl Into<String>) {
        if let Some(previous) = self.active_turn.take() {
            self.checkpoints.push(previous);
        }
        let turn_index = self.next_turn_index;
        self.next_turn_index += 1;
        let preview = prompt_preview
            .into()
            .replace('\n', " ")
            .chars()
            .take(80)
            .collect();
        self.active_turn = Some(TurnCheckpoint {
            id: id.into(),
            turn_index,
            prompt_preview: preview,
            timestamp: Utc::now(),
            snapshots: Vec::new(),
        });
    }

    /// Records a file's state before it is modified during the active turn.
    ///
    /// If the file has already been snapshotted in this turn, the original
    /// pre-turn snapshot is preserved and this call is a no-op.
    pub fn record_file_before_write(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let Some(active) = self.active_turn.as_mut() else {
            return Ok(());
        };
        let target = normalize_path(path.as_ref());
        if active.snapshots.iter().any(|s| s.path == target) {
            return Ok(());
        }
        let snapshot = if target.exists() {
            let content = std::fs::read_to_string(&target)?;
            FileSnapshot {
                path: target,
                existed: true,
                content: Some(content),
            }
        } else {
            FileSnapshot {
                path: target,
                existed: false,
                content: None,
            }
        };
        active.snapshots.push(snapshot);
        Ok(())
    }

    /// Finalizes the active turn and appends it to checkpoint history.
    pub fn finish_turn(&mut self) -> Option<TurnCheckpoint> {
        let finished = self.active_turn.take()?;
        self.checkpoints.push(finished.clone());
        Some(finished)
    }

    /// Lists all finalized checkpoints in chronological order.
    pub fn list(&self) -> &[TurnCheckpoint] {
        &self.checkpoints
    }

    /// Rewinds modified files to their state before the checkpoint matching
    /// `id_or_turn` (by checkpoint `id` or numeric `turn_index`).
    ///
    /// Restores overwritten files, deletes files created after that point,
    /// truncates checkpoint history to remove rewound turns, and returns the
    /// deduplicated list of restored/deleted paths.
    pub fn rewind_to(&mut self, id_or_turn: &str) -> io::Result<Vec<PathBuf>> {
        let target_idx = self
            .checkpoints
            .iter()
            .position(|c| c.id == id_or_turn)
            .or_else(|| {
                let turn_num = id_or_turn.parse::<usize>().ok()?;
                self.checkpoints
                    .iter()
                    .position(|c| c.turn_index == turn_num)
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("checkpoint '{id_or_turn}' not found"),
                )
            })?;

        let mut touched = Vec::new();
        let mut seen = HashSet::new();

        // Undo any in-progress turn first.
        if let Some(active) = self.active_turn.take() {
            for snap in active.snapshots.iter().rev() {
                restore_snapshot(snap)?;
                if seen.insert(snap.path.clone()) {
                    touched.push(snap.path.clone());
                }
            }
        }

        // Undo turns from latest back down to and including target_idx.
        let rewound: Vec<TurnCheckpoint> = self.checkpoints.drain(target_idx..).collect();
        for cp in rewound.iter().rev() {
            for snap in cp.snapshots.iter().rev() {
                restore_snapshot(snap)?;
                if seen.insert(snap.path.clone()) {
                    touched.push(snap.path.clone());
                }
            }
        }

        self.next_turn_index = self
            .checkpoints
            .last()
            .map(|c| c.turn_index + 1)
            .unwrap_or(1);

        Ok(touched)
    }

    /// Persists finalized checkpoints to disk as JSON. No-op for in-memory managers.
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let payload = PersistedCheckpoints {
            session_id: self.session_id.clone(),
            next_turn_index: self.next_turn_index,
            checkpoints: self.checkpoints.clone(),
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }

    /// Loads checkpoint history from disk. If the file does not exist, leaves
    /// current state unchanged and returns `Ok(())`.
    pub fn load(&mut self) -> io::Result<()> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        if !path.is_file() {
            return Ok(());
        }
        let text = std::fs::read_to_string(path)?;
        let payload: PersistedCheckpoints = serde_json::from_str(&text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        self.session_id = payload.session_id;
        self.checkpoints = payload.checkpoints;
        self.next_turn_index = payload.next_turn_index.max(
            self.checkpoints
                .last()
                .map(|c| c.turn_index + 1)
                .unwrap_or(1),
        );
        self.active_turn = None;
        Ok(())
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn restore_snapshot(snap: &FileSnapshot) -> io::Result<()> {
    if snap.existed {
        if let Some(parent) = snap.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&snap.path, snap.content.as_deref().unwrap_or_default())
    } else {
        match std::fs::remove_file(&snap.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kraut-checkpoint-{label}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn record_and_rewind_restores_modified_and_deletes_created_files() {
        let dir = temp_dir("rewind");
        let existing = dir.join("existing.txt");
        let created = dir.join("created.txt");
        std::fs::write(&existing, "v0").unwrap();

        let mut mgr = CheckpointManager::in_memory("sess-1");

        // Turn 1: modify existing file twice (should preserve v0), create new file.
        mgr.begin_turn("t1", "first turn");
        mgr.record_file_before_write(&existing).unwrap();
        std::fs::write(&existing, "v1").unwrap();
        mgr.record_file_before_write(&existing).unwrap();
        std::fs::write(&existing, "v2").unwrap();
        mgr.record_file_before_write(&created).unwrap();
        std::fs::write(&created, "new content").unwrap();
        mgr.finish_turn().unwrap();

        // Turn 2: modify existing file again.
        mgr.begin_turn("t2", "second turn");
        mgr.record_file_before_write(&existing).unwrap();
        std::fs::write(&existing, "v3").unwrap();
        mgr.finish_turn().unwrap();

        assert_eq!(mgr.list().len(), 2);

        // Rewind to turn 2 by numeric index: restores v2, keeps created file.
        let touched = mgr.rewind_to("2").unwrap();
        assert_eq!(touched, vec![existing.clone()]);
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "v2");
        assert!(created.exists());
        assert_eq!(mgr.list().len(), 1);

        // Rewind to turn 1 by id: restores v0 and deletes created file.
        let touched = mgr.rewind_to("t1").unwrap();
        assert_eq!(touched.len(), 2);
        assert!(touched.contains(&existing));
        assert!(touched.contains(&created));
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "v0");
        assert!(!created.exists());
        assert!(mgr.list().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = temp_dir("persist");
        let store_path = dir.join("sess-persist.json");
        let target = dir.join("file.rs");
        std::fs::write(&target, "fn main() {}\n").unwrap();

        let mut mgr = CheckpointManager::with_path("sess-persist", store_path.clone());
        mgr.begin_turn("cp-alpha", "edit main");
        mgr.record_file_before_write(&target).unwrap();
        std::fs::write(&target, "fn main() { println!(\"hi\"); }\n").unwrap();
        mgr.finish_turn().unwrap();
        mgr.save().unwrap();

        assert!(store_path.is_file());

        let mut loaded = CheckpointManager::with_path("sess-persist", store_path);
        loaded.load().unwrap();
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].id, "cp-alpha");
        assert_eq!(loaded.list()[0].turn_index, 1);

        loaded.rewind_to("cp-alpha").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "fn main() {}\n");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_missing_checkpoint_returns_not_found() {
        let mut mgr = CheckpointManager::in_memory("sess-miss");
        let err = mgr.rewind_to("nope").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn record_without_active_turn_is_noop() {
        let dir = temp_dir("noop");
        let file = dir.join("a.txt");
        let mut mgr = CheckpointManager::in_memory("sess-noop");
        mgr.record_file_before_write(&file).unwrap();
        assert!(mgr.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_path_uses_kraut_checkpoints_dir() {
        let mgr = CheckpointManager::new("abc-123");
        if let Some(p) = mgr.path() {
            assert!(p.ends_with(".kraut/checkpoints/abc-123.json"));
        }
    }
}
