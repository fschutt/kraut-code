use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ReadKey {
    path: PathBuf,
    offset: u64,
    limit: u64,
}

#[derive(Debug, Clone)]
struct ReadFingerprint {
    size: u64,
    mtime: Option<SystemTime>,
    content_hash: u64,
}

/// Tracks `Read` tool results within a session so unchanged re-reads can return
/// a tiny reference stub instead of burning input tokens on duplicate file contents.
#[derive(Debug, Default, Clone)]
pub struct ReadDedupCache {
    entries: HashMap<ReadKey, ReadFingerprint>,
}

impl ReadDedupCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Check whether a `Read` of `path` (with `offset`/`limit`) matches the last
    /// unchanged snapshot sent in this session. If unchanged, returns a compact stub.
    /// Otherwise records the new fingerprint and returns `None`.
    pub fn check_or_record(
        &mut self,
        path: &Path,
        offset: u64,
        limit: u64,
        output: &str,
    ) -> Option<String> {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let meta = std::fs::metadata(&canonical).ok();
        let size = meta
            .as_ref()
            .map(|m| m.len())
            .unwrap_or(output.len() as u64);
        let mtime = meta.and_then(|m| m.modified().ok());
        let content_hash = fnv1a_64(output.as_bytes());
        let lines = output.lines().count();
        let key = ReadKey {
            path: canonical.clone(),
            offset,
            limit,
        };

        if let Some(prev) = self.entries.get(&key)
            && prev.size == size
            && prev.mtime == mtime
            && prev.content_hash == content_hash
        {
            return Some(format!(
                "[Unchanged since earlier Read of {} ({lines} line(s), {size} bytes). \
                 Refer to the previous Read output above.]",
                path.display()
            ));
        }

        self.entries.insert(
            key,
            ReadFingerprint {
                size,
                mtime,
                content_hash,
            },
        );
        None
    }

    /// Invalidate cached entries for a file after `Write` or `Edit`.
    pub fn invalidate_path(&mut self, path: &Path) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.entries
            .retain(|k, _| k.path != canonical && k.path != path);
    }

    /// Clear all cached fingerprints (e.g. after `/compact`, `/rewind`, or potentially mutating `Bash`).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_unchanged_read_and_invalidates_on_write() {
        let tmp = std::env::temp_dir().join(format!("kraut-dedup-{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, "hello\nworld\n").unwrap();

        let mut cache = ReadDedupCache::new();
        assert!(
            cache
                .check_or_record(&tmp, 1, 100, "1\thello\n2\tworld")
                .is_none()
        );
        let stub = cache.check_or_record(&tmp, 1, 100, "1\thello\n2\tworld");
        assert!(stub.is_some());
        assert!(stub.unwrap().contains("Unchanged since earlier Read"));

        // Different slice should not collide.
        assert!(cache.check_or_record(&tmp, 2, 10, "2\tworld").is_none());

        // Invalidate simulates Edit/Write.
        cache.invalidate_path(&tmp);
        assert!(
            cache
                .check_or_record(&tmp, 1, 100, "1\thello\n2\tworld")
                .is_none()
        );

        // Content change also misses.
        std::fs::write(&tmp, "hello\nchanged\n").unwrap();
        assert!(
            cache
                .check_or_record(&tmp, 1, 100, "1\thello\n2\tchanged")
                .is_none()
        );

        let _ = std::fs::remove_file(&tmp);
    }
}
