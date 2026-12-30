use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use uuid::Uuid;

/// Lifecycle state of a detached background agent process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BgStatus {
    Running,
    Exited,
    Stopped,
}

impl fmt::Display for BgStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Stopped => "stopped",
        };
        f.write_str(label)
    }
}

/// Persisted metadata for a single detached background agent stored in `<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BgAgentRecord {
    pub id: String,
    pub name: Option<String>,
    pub pid: u32,
    pub cwd: PathBuf,
    pub worktree: Option<PathBuf>,
    pub session_id: String,
    pub prompt: String,
    pub model: Option<String>,
    pub log_path: PathBuf,
    pub started_at: DateTime<Utc>,
    pub status: BgStatus,
}

/// Manages detached local background agent processes backed by `~/.kraut/bg/`.
#[derive(Debug, Clone)]
pub struct BgManager {
    dir: PathBuf,
}

impl Default for BgManager {
    fn default() -> Self {
        Self::new()
    }
}

impl BgManager {
    /// Creates a manager storing metadata and logs in `~/.kraut/bg/`.
    pub fn new() -> Self {
        let dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".kraut")
            .join("bg");
        Self { dir }
    }

    /// Creates a manager backed by an explicit storage directory (useful for tests).
    pub fn with_dir(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Returns the storage directory used by this manager.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Spawns a detached child process with stdin detached and stdout/stderr appended to `<id>.log`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &self,
        exe: &Path,
        args: &[String],
        cwd: &Path,
        session_id: &str,
        name: Option<&str>,
        prompt: &str,
        model: Option<&str>,
        worktree: Option<&Path>,
    ) -> anyhow::Result<BgAgentRecord> {
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("failed to create bg directory '{}'", self.dir.display()))?;

        let id = Uuid::new_v4().simple().to_string();
        let log_path = self.dir.join(format!("{id}.log"));
        let stdout_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log_path)
            .with_context(|| format!("failed to create log file '{}'", log_path.display()))?;
        let stderr_file = stdout_file
            .try_clone()
            .with_context(|| format!("failed to clone log handle '{}'", log_path.display()))?;

        let mut cmd = Command::new(exe);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout_file))
            .stderr(Stdio::from(stderr_file));

        // Put the detached agent in its own process group without using unsafe code
        // so terminal signals sent to the parent do not tear it down.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        let child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn background agent '{}' in '{}'",
                exe.display(),
                cwd.display()
            )
        })?;
        let pid = child.id();
        drop(child);

        let record = BgAgentRecord {
            id,
            name: name.map(str::to_string),
            pid,
            cwd: cwd.to_path_buf(),
            worktree: worktree.map(Path::to_path_buf),
            session_id: session_id.to_string(),
            prompt: prompt.to_string(),
            model: model.map(str::to_string),
            log_path,
            started_at: Utc::now(),
            status: BgStatus::Running,
        };

        self.save_record(&record)?;
        Ok(record)
    }

    /// Lists all recorded background agents, refreshing liveness for entries marked `Running`.
    /// Results are sorted newest-first by `started_at`.
    pub fn list(&self) -> Vec<BgAgentRecord> {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };

        let mut records = Vec::new();
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(mut record) = serde_json::from_str::<BgAgentRecord>(&raw) else {
                continue;
            };

            if record.status == BgStatus::Running && !is_pid_alive(record.pid) {
                record.status = BgStatus::Exited;
                let _ = self.save_record(&record);
            }

            records.push(record);
        }

        records.sort_by_key(|a| std::cmp::Reverse(a.started_at));
        records
    }

    /// Finds an agent matching exact ID, exact name (case-insensitive), ID prefix, or name substring.
    pub fn find(&self, id_or_name: &str) -> Option<BgAgentRecord> {
        let needle = id_or_name.trim();
        if needle.is_empty() {
            return None;
        }
        let needle_lower = needle.to_ascii_lowercase();
        let records = self.list();

        if let Some(exact_id) = records.iter().find(|r| r.id == needle) {
            return Some(exact_id.clone());
        }
        if let Some(exact_name) = records.iter().find(|r| {
            r.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(needle))
        }) {
            return Some(exact_name.clone());
        }
        if let Some(prefix_id) = records
            .iter()
            .find(|r| r.id.to_ascii_lowercase().starts_with(&needle_lower))
        {
            return Some(prefix_id.clone());
        }
        records.into_iter().find(|r| {
            r.name
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().contains(&needle_lower))
        })
    }

    /// Reads logs for the matching background agent. Passing `tail_lines == 0` returns the full file.
    pub fn read_logs(&self, id_or_name: &str, tail_lines: usize) -> anyhow::Result<String> {
        let record = self
            .find(id_or_name)
            .with_context(|| format!("no background agent matching '{id_or_name}'"))?;

        let content = match fs::read_to_string(&record.log_path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("failed to read log file '{}'", record.log_path.display())
                });
            }
        };

        if tail_lines == 0 {
            return Ok(content);
        }

        let had_trailing_newline = content.ends_with('\n');
        let lines: Vec<&str> = content.lines().collect();
        let start = lines.len().saturating_sub(tail_lines);
        let mut out = lines[start..].join("\n");
        if had_trailing_newline && !out.is_empty() {
            out.push('\n');
        }
        Ok(out)
    }

    /// Sends a termination signal to a running background agent and records it as `Stopped`.
    pub fn stop(&self, id_or_name: &str) -> anyhow::Result<BgAgentRecord> {
        let mut record = self
            .find(id_or_name)
            .with_context(|| format!("no background agent matching '{id_or_name}'"))?;

        if record.status == BgStatus::Running && is_pid_alive(record.pid) {
            terminate_pid(record.pid).with_context(|| {
                format!(
                    "failed to stop background agent '{}' (pid {})",
                    record.id, record.pid
                )
            })?;
        }

        record.status = BgStatus::Stopped;
        self.save_record(&record)?;
        Ok(record)
    }

    /// Deletes metadata and log files for a background agent.
    /// Refuses to remove a still-running agent unless `force` is `true`.
    pub fn remove(&self, id_or_name: &str, force: bool) -> anyhow::Result<BgAgentRecord> {
        let record = self
            .find(id_or_name)
            .with_context(|| format!("no background agent matching '{id_or_name}'"))?;

        if record.status == BgStatus::Running && is_pid_alive(record.pid) {
            if !force {
                bail!(
                    "background agent '{}' is still running (pid {}); stop it first or pass force",
                    record.id,
                    record.pid
                );
            }
            let _ = terminate_pid(record.pid);
        }

        let json_path = self.metadata_path(&record.id);
        ignore_not_found(fs::remove_file(&json_path))
            .with_context(|| format!("failed to remove metadata '{}'", json_path.display()))?;
        ignore_not_found(fs::remove_file(&record.log_path))
            .with_context(|| format!("failed to remove log '{}'", record.log_path.display()))?;

        Ok(record)
    }

    fn metadata_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn save_record(&self, record: &BgAgentRecord) -> anyhow::Result<()> {
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("failed to create bg directory '{}'", self.dir.display()))?;
        let path = self.metadata_path(&record.id);
        let tmp_path = self.dir.join(format!("{}.json.tmp", record.id));
        let json = serde_json::to_string_pretty(record)
            .context("failed to serialize background agent metadata")?;
        fs::write(&tmp_path, json)
            .with_context(|| format!("failed to write metadata '{}'", tmp_path.display()))?;
        fs::rename(&tmp_path, &path)
            .with_context(|| format!("failed to finalize metadata '{}'", path.display()))?;
        Ok(())
    }
}

fn ignore_not_found(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let pid_str = pid.to_string();
    let Ok(status) = Command::new("kill")
        .args(["-0", &pid_str])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    else {
        return false;
    };
    if !status.success() {
        return false;
    }
    // `kill -0` succeeds for unreaped zombie children; check `ps` state so exited
    // children spawned by the same process are accurately reported as not alive.
    if let Ok(output) = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid_str])
        .output()
        && output.status.success()
    {
        let stat = String::from_utf8_lossy(&output.stdout);
        if stat.trim().starts_with('Z') {
            return false;
        }
    }
    true
}

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let filter = format!("PID eq {pid}");
    let Ok(output) = Command::new("tasklist")
        .args(["/FI", &filter, "/NH"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let pid_str = pid.to_string();
    stdout
        .lines()
        .any(|line| line.split_whitespace().any(|tok| tok == pid_str))
}

#[cfg(not(any(unix, windows)))]
fn is_pid_alive(_pid: u32) -> bool {
    false
}

#[cfg(unix)]
fn terminate_pid(pid: u32) -> anyhow::Result<()> {
    let pid_str = pid.to_string();
    let status = Command::new("kill")
        .args(["-TERM", &pid_str])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("failed to invoke `kill`")?;
    if !status.success() && is_pid_alive(pid) {
        bail!("kill -TERM {pid} exited with status {status}");
    }
    Ok(())
}

#[cfg(windows)]
fn terminate_pid(pid: u32) -> anyhow::Result<()> {
    let pid_str = pid.to_string();
    let status = Command::new("taskkill")
        .args(["/PID", &pid_str, "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("failed to invoke `taskkill`")?;
    if !status.success() && is_pid_alive(pid) {
        bail!("taskkill /PID {pid} exited with status {status}");
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn terminate_pid(_pid: u32) -> anyhow::Result<()> {
    bail!("terminating background agents is not supported on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::time::{Duration, Instant};

    #[cfg(unix)]
    fn unique_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kraut-bg-test-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[cfg(unix)]
    fn wait_for_log_contains(manager: &BgManager, id: &str, needle: &str, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Ok(logs) = manager.read_logs(id, 0)
                && logs.contains(needle)
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!(
            "timed out waiting for logs of {id} to contain {needle:?}; got {:?}",
            manager.read_logs(id, 0)
        );
    }

    #[test]
    fn bg_status_display() {
        assert_eq!(BgStatus::Running.to_string(), "running");
        assert_eq!(BgStatus::Exited.to_string(), "exited");
        assert_eq!(BgStatus::Stopped.to_string(), "stopped");
    }

    #[cfg(unix)]
    #[test]
    fn spawn_list_find_logs_and_remove_short_process() {
        let dir = unique_temp_dir("short");
        let manager = BgManager::with_dir(dir.clone());
        let args = vec![
            "-c".to_string(),
            "echo hi; echo line2; echo line3; sleep 0.1".to_string(),
        ];

        let rec = manager
            .spawn(
                Path::new("sh"),
                &args,
                &dir,
                "sess-1",
                Some("demo-worker"),
                "say hi",
                Some("claude-sonnet"),
                None,
            )
            .expect("spawn bg process");

        assert_eq!(rec.status, BgStatus::Running);
        assert_eq!(rec.name.as_deref(), Some("demo-worker"));
        assert_eq!(rec.session_id, "sess-1");
        assert_eq!(rec.model.as_deref(), Some("claude-sonnet"));
        assert!(dir.join(format!("{}.json", rec.id)).exists());
        assert!(rec.log_path.exists());

        // Find by exact ID, short prefix, and name substring.
        let short_id = &rec.id[..8];
        assert_eq!(manager.find(&rec.id).map(|r| r.id), Some(rec.id.clone()));
        assert_eq!(manager.find(short_id).map(|r| r.id), Some(rec.id.clone()));
        assert_eq!(manager.find("worker").map(|r| r.id), Some(rec.id.clone()));
        assert_eq!(
            manager.find("DEMO-WORKER").map(|r| r.id),
            Some(rec.id.clone())
        );
        assert!(manager.find("nonexistent").is_none());

        wait_for_log_contains(&manager, &rec.id, "line3", Duration::from_secs(3));
        let full_logs = manager.read_logs(&rec.id, 0).expect("read full logs");
        assert!(full_logs.contains("hi"));
        assert!(full_logs.contains("line3"));

        let tail_logs = manager.read_logs(short_id, 2).expect("read tail logs");
        assert!(!tail_logs.contains("hi\n"));
        assert!(tail_logs.contains("line2"));
        assert!(tail_logs.contains("line3"));

        // Wait for natural exit and ensure list() updates status.
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut exited = false;
        while Instant::now() < deadline {
            if let Some(found) = manager.find(&rec.id)
                && found.status == BgStatus::Exited
            {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(exited, "expected short process to transition to Exited");

        let removed = manager
            .remove("worker", false)
            .expect("remove exited agent");
        assert_eq!(removed.id, rec.id);
        assert!(!dir.join(format!("{}.json", rec.id)).exists());
        assert!(!rec.log_path.exists());
        assert!(manager.list().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn stop_and_force_remove_running_process() {
        let dir = unique_temp_dir("stop");
        let manager = BgManager::with_dir(dir.clone());
        let args = vec!["-c".to_string(), "echo started; sleep 30".to_string()];

        let rec = manager
            .spawn(
                Path::new("sh"),
                &args,
                &dir,
                "sess-2",
                Some("sleeper"),
                "sleep",
                None,
                Some(Path::new("/tmp/fake-wt")),
            )
            .expect("spawn sleeper");

        wait_for_log_contains(&manager, &rec.id, "started", Duration::from_secs(3));

        // Non-forced remove must refuse while running.
        let err = manager
            .remove(&rec.id, false)
            .expect_err("refuse removing running process without force");
        assert!(err.to_string().contains("still running"));

        let stopped = manager.stop("sleeper").expect("stop running process");
        assert_eq!(stopped.status, BgStatus::Stopped);
        assert_eq!(stopped.worktree, Some(PathBuf::from("/tmp/fake-wt")));

        // Status stays Stopped after list().
        let listed = manager.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].status, BgStatus::Stopped);

        let removed = manager
            .remove(&rec.id, false)
            .expect("remove stopped agent");
        assert_eq!(removed.id, rec.id);
        assert!(manager.list().is_empty());

        // Also test force-remove on a running process.
        let rec2 = manager
            .spawn(
                Path::new("sh"),
                &args,
                &dir,
                "sess-3",
                Some("sleeper-force"),
                "sleep",
                None,
                None,
            )
            .expect("spawn second sleeper");
        wait_for_log_contains(&manager, &rec2.id, "started", Duration::from_secs(3));

        let removed2 = manager
            .remove(&rec2.id, true)
            .expect("force remove running agent");
        assert_eq!(removed2.id, rec2.id);
        assert!(manager.list().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
