use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrustFileData {
    #[serde(default)]
    trusted: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    revoked: BTreeSet<String>,
}

/// Persistent folder trust store backed by `~/.kraut/trust.json`.
/// Also honors `projects.<path>.hasTrustDialogAccepted` from `~/.claude.json`
/// so folders already trusted in Claude Code are automatically trusted here.
#[derive(Debug, Clone)]
pub struct TrustStore {
    kraut_path: PathBuf,
    data: TrustFileData,
    claude_trusted: BTreeSet<String>,
}

impl TrustStore {
    pub fn load() -> Self {
        let home = dirs::home_dir();
        let kraut_path = home
            .as_ref()
            .map(|h| h.join(".kraut").join("trust.json"))
            .unwrap_or_else(|| PathBuf::from(".kraut/trust.json"));
        let claude_path = home.map(|h| h.join(".claude.json"));
        Self::load_from(kraut_path, claude_path)
    }

    pub fn load_from(kraut_path: PathBuf, claude_path: Option<PathBuf>) -> Self {
        let data = if kraut_path.is_file() {
            std::fs::read_to_string(&kraut_path)
                .ok()
                .and_then(|text| serde_json::from_str::<TrustFileData>(&text).ok())
                .unwrap_or_default()
        } else {
            TrustFileData::default()
        };

        let claude_trusted = claude_path
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|val| parse_claude_trusted_projects(&val))
            .unwrap_or_default();

        Self {
            kraut_path,
            data,
            claude_trusted,
        }
    }

    pub fn is_trusted(&self, path: &Path) -> bool {
        let keys = path_keys(path);
        if keys.iter().any(|k| self.data.revoked.contains(k)) {
            return false;
        }
        keys.iter()
            .any(|k| self.data.trusted.contains(k) || self.claude_trusted.contains(k))
    }

    pub fn trust(&mut self, path: &Path) -> std::io::Result<()> {
        let canonical = normalize_path(path);
        for k in path_keys(path) {
            self.data.revoked.remove(&k);
        }
        self.data.trusted.insert(canonical);
        self.save()
    }

    pub fn revoke(&mut self, path: &Path) -> std::io::Result<()> {
        let keys = path_keys(path);
        for k in &keys {
            self.data.trusted.remove(k);
        }
        let was_claude = keys.iter().any(|k| self.claude_trusted.contains(k));
        if was_claude {
            self.data.revoked.insert(normalize_path(path));
        }
        self.save()
    }

    pub fn trusted_paths(&self) -> Vec<String> {
        let mut all = BTreeSet::new();
        for p in self.data.trusted.iter().chain(self.claude_trusted.iter()) {
            if !self.data.revoked.contains(p) {
                all.insert(p.clone());
            }
        }
        all.into_iter().collect()
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.kraut_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&self.kraut_path, json)
    }
}

fn parse_claude_trusted_projects(val: &Value) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let Some(projects) = val.get("projects").and_then(Value::as_object) else {
        return set;
    };
    for (proj_path, entry) in projects {
        let accepted = entry
            .get("hasTrustDialogAccepted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if accepted {
            for k in path_keys(Path::new(proj_path)) {
                set.insert(k);
            }
        }
    }
    set
}

fn normalize_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_trailing_slashes(&resolved.to_string_lossy())
}

fn path_keys(path: &Path) -> Vec<String> {
    let raw = strip_trailing_slashes(&path.to_string_lossy());
    let norm = normalize_path(path);
    if raw == norm {
        vec![norm]
    } else {
        vec![norm, raw]
    }
}

fn strip_trailing_slashes(s: &str) -> String {
    if s == "/" {
        return "/".to_string();
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kraut-trust-test-{}-{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn trust_store_roundtrip_and_revoke() {
        let root = temp_dir("roundtrip");
        let kraut_file = root.join(".kraut").join("trust.json");
        let project = root.join("my-project");
        std::fs::create_dir_all(&project).unwrap();

        let mut store = TrustStore::load_from(kraut_file.clone(), None);
        assert!(!store.is_trusted(&project));

        store.trust(&project).unwrap();
        assert!(store.is_trusted(&project));

        let reloaded = TrustStore::load_from(kraut_file.clone(), None);
        assert!(reloaded.is_trusted(&project));

        let mut store2 = reloaded;
        store2.revoke(&project).unwrap();
        assert!(!store2.is_trusted(&project));

        let reloaded2 = TrustStore::load_from(kraut_file, None);
        assert!(!reloaded2.is_trusted(&project));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trust_store_inherits_and_can_revoke_claude_json() {
        let root = temp_dir("claude-inherit");
        let kraut_file = root.join(".kraut").join("trust.json");
        let claude_file = root.join(".claude.json");
        let project_trusted = root.join("trusted-proj");
        let project_untrusted = root.join("untrusted-proj");
        std::fs::create_dir_all(&project_trusted).unwrap();
        std::fs::create_dir_all(&project_untrusted).unwrap();

        let claude_json = serde_json::json!({
            "projects": {
                project_trusted.to_string_lossy(): { "hasTrustDialogAccepted": true },
                project_untrusted.to_string_lossy(): { "hasTrustDialogAccepted": false }
            }
        });
        std::fs::write(&claude_file, serde_json::to_string(&claude_json).unwrap()).unwrap();

        let mut store = TrustStore::load_from(kraut_file.clone(), Some(claude_file.clone()));
        assert!(store.is_trusted(&project_trusted));
        assert!(!store.is_trusted(&project_untrusted));

        store.revoke(&project_trusted).unwrap();
        let reloaded = TrustStore::load_from(kraut_file, Some(claude_file));
        assert!(!reloaded.is_trusted(&project_trusted));

        let _ = std::fs::remove_dir_all(&root);
    }
}
