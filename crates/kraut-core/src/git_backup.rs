use crate::sessions_hub::{UnifiedSession, format_bytes};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitHost {
    GitHub,
    GitLab,
}

impl GitHost {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub (gh)",
            Self::GitLab => "GitLab (glab)",
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedGitHost {
    pub host: GitHost,
    pub account: Option<String>,
    pub authenticated: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GitBackupReport {
    pub host: String,
    pub repo: String,
    pub sessions_pushed: usize,
    pub sessions_deleted_locally: usize,
    pub bytes_freed: u64,
    pub unique_images_extracted: usize,
    pub duplicate_images_deduped: usize,
    pub failed_sessions: Vec<(String, String)>,
}

/// Live step-by-step progress event emitted while archiving sessions to a private Git repo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitBackupProgress {
    pub current: usize,
    pub total: usize,
    pub percent: f32,
    /// One of `"preparing"`, `"unpacking"`, `"committing"`, `"pushing"`, `"verifying"`, `"deleting"`, `"done"`, `"error"`.
    pub stage: String,
    pub session_id: String,
    pub session_date: String,
    pub source: String,
    pub destination: String,
    pub bytes: u64,
    pub deleted_path: Option<String>,
    pub message: String,
}

/// Detect whether the user is signed in with `gh` (GitHub) or `glab` (GitLab).
pub fn detect_git_hosts() -> Vec<DetectedGitHost> {
    let mut found = Vec::new();
    if let Some(h) = check_gh() {
        found.push(h);
    }
    if let Some(g) = check_glab() {
        found.push(g);
    }
    found
}

fn check_gh() -> Option<DetectedGitHost> {
    let out = Command::new("gh").args(["auth", "status"]).output().ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        return None;
    }
    let account = combined.lines().find_map(|l| {
        let trimmed = l.trim();
        if let Some(rest) = trimmed.split("account ").nth(1) {
            return rest.split_whitespace().next().map(str::to_string);
        }
        None
    });
    Some(DetectedGitHost {
        host: GitHost::GitHub,
        account,
        authenticated: true,
    })
}

fn check_glab() -> Option<DetectedGitHost> {
    let out = Command::new("glab")
        .args(["auth", "status"])
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        return None;
    }
    let account = combined.lines().find_map(|l| {
        let trimmed = l.trim();
        if let Some(rest) = trimmed.split("as ").nth(1) {
            return rest.split_whitespace().next().map(str::to_string);
        }
        None
    });
    Some(DetectedGitHost {
        host: GitHost::GitLab,
        account,
        authenticated: true,
    })
}

/// Ensure a **private** backup repository exists on GitHub (`gh`) or GitLab (`glab`)
/// and return its local staging clone path under `~/.kraut/git-backup/<repo>`.
pub fn ensure_private_backup_repo(host: GitHost, repo_name: &str) -> anyhow::Result<PathBuf> {
    let stage_root = dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("git-backup");
    std::fs::create_dir_all(&stage_root)?;
    let local_dir = stage_root.join(repo_name);

    match host {
        GitHost::GitHub => {
            let exists = Command::new("gh")
                .args(["repo", "view", repo_name])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !exists {
                let status = Command::new("gh")
                    .args([
                        "repo",
                        "create",
                        repo_name,
                        "--private",
                        "--description",
                        "Private Kraut Code AI session archive (unpacked JSONL + deduplicated media)",
                    ])
                    .status()?;
                if !status.success() {
                    anyhow::bail!("Failed to create private GitHub repo '{repo_name}' via `gh`.");
                }
            }
            if !local_dir.join(".git").is_dir() {
                let status = Command::new("gh")
                    .args(["repo", "clone", repo_name, &local_dir.display().to_string()])
                    .status()?;
                if !status.success() {
                    anyhow::bail!("Failed to clone private GitHub repo '{repo_name}'.");
                }
            }
        }
        GitHost::GitLab => {
            let exists = Command::new("glab")
                .args(["repo", "view", repo_name])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !exists {
                let status = Command::new("glab")
                    .args([
                        "repo",
                        "create",
                        repo_name,
                        "--private",
                        "--description",
                        "Private Kraut Code AI session archive (unpacked JSONL + deduplicated media)",
                    ])
                    .status()?;
                if !status.success() {
                    anyhow::bail!("Failed to create private GitLab repo '{repo_name}' via `glab`.");
                }
            }
            if !local_dir.join(".git").is_dir() {
                let status = Command::new("glab")
                    .args(["repo", "clone", repo_name, &local_dir.display().to_string()])
                    .status()?;
                if !status.success() {
                    anyhow::bail!("Failed to clone private GitLab repo '{repo_name}'.");
                }
            }
        }
    }

    Ok(local_dir)
}

/// Unpack a single session into `<repo_dir>/<source>/<session_id>/` (one session = one folder),
/// extracting inline base64 images into shared deduplicated `<repo_dir>/media/<hash>.<ext>`,
/// commit it, push to `origin`, verify the remote HEAD matches local HEAD, and **only then**
/// optionally delete the local copy!
pub fn backup_sessions_to_git(
    host: GitHost,
    repo_name: &str,
    sessions: &[UnifiedSession],
    delete_local_after_verify: bool,
    dry_run: bool,
) -> anyhow::Result<GitBackupReport> {
    backup_sessions_to_git_with_progress(
        host,
        repo_name,
        sessions,
        delete_local_after_verify,
        dry_run,
        |_| {},
    )
}

/// Same as [`backup_sessions_to_git`], always processing **oldest first** and invoking
/// `on_progress` at every stage (unpacking, committing, pushing, verifying, deleting).
pub fn backup_sessions_to_git_with_progress<F>(
    host: GitHost,
    repo_name: &str,
    sessions: &[UnifiedSession],
    delete_local_after_verify: bool,
    dry_run: bool,
    mut on_progress: F,
) -> anyhow::Result<GitBackupReport>
where
    F: FnMut(GitBackupProgress),
{
    let mut ordered = sessions.to_vec();
    ordered.sort_by_key(|s| (s.modified, s.id.clone()));

    let mut report = GitBackupReport {
        host: host.label().to_string(),
        repo: repo_name.to_string(),
        ..Default::default()
    };

    if dry_run {
        report.sessions_pushed = ordered.len();
        if delete_local_after_verify {
            report.bytes_freed = ordered.iter().map(|s| s.size_bytes).sum();
        }
        return Ok(report);
    }

    let total = ordered.len();
    on_progress(GitBackupProgress {
        current: 0,
        total,
        percent: 0.0,
        stage: "preparing".to_string(),
        session_id: String::new(),
        session_date: String::new(),
        source: host.label().to_string(),
        destination: format!("private repo '{repo_name}'"),
        bytes: 0,
        deleted_path: None,
        message: format!(
            "Preparing private repo '{repo_name}' on {} ({total} session(s), oldest first)…",
            host.label()
        ),
    });

    let repo_dir = ensure_private_backup_repo(host, repo_name)?;
    let mut seen_media = load_existing_media_set(&repo_dir.join("media"));

    for (idx, session) in ordered.iter().enumerate() {
        let current = idx + 1;
        match backup_one_session(
            &repo_dir,
            repo_name,
            session,
            current,
            total,
            &mut seen_media,
            &mut report,
            delete_local_after_verify,
            &mut on_progress,
        ) {
            Ok(()) => {
                report.sessions_pushed += 1;
            }
            Err(e) => {
                let err_msg = e.to_string();
                let pct = if total == 0 {
                    100.0
                } else {
                    (current as f32 / total as f32) * 100.0
                };
                on_progress(GitBackupProgress {
                    current,
                    total,
                    percent: pct,
                    stage: "error".to_string(),
                    session_id: session.id.clone(),
                    session_date: session.modified.format("%Y-%m-%d").to_string(),
                    source: session.source.label().to_string(),
                    destination: format!("{repo_name}/{}/{}", session.source.slug(), session.id),
                    bytes: session.size_bytes,
                    deleted_path: None,
                    message: format!(
                        "[{current}/{total}] FAILED {} (local copy KEPT): {err_msg}",
                        session.id.chars().take(12).collect::<String>()
                    ),
                });
                report.failed_sessions.push((session.id.clone(), err_msg));
            }
        }
    }

    on_progress(GitBackupProgress {
        current: total,
        total,
        percent: 100.0,
        stage: "done".to_string(),
        session_id: String::new(),
        session_date: String::new(),
        source: host.label().to_string(),
        destination: format!("private repo '{repo_name}'"),
        bytes: report.bytes_freed,
        deleted_path: None,
        message: format!(
            "Done: {} pushed, {} deleted locally ({} freed), {} failed",
            report.sessions_pushed,
            report.sessions_deleted_locally,
            format_bytes(report.bytes_freed),
            report.failed_sessions.len()
        ),
    });

    Ok(report)
}

fn load_existing_media_set(media_dir: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(rd) = std::fs::read_dir(media_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            set.insert(format!("media/{name}"));
        }
    }
    set
}

#[allow(clippy::too_many_arguments)]
fn backup_one_session<F>(
    repo_dir: &Path,
    repo_name: &str,
    session: &UnifiedSession,
    current: usize,
    total: usize,
    seen_media: &mut HashSet<String>,
    report: &mut GitBackupReport,
    delete_local: bool,
    on_progress: &mut F,
) -> anyhow::Result<()>
where
    F: FnMut(GitBackupProgress),
{
    let short_id: String = session.id.chars().take(12).collect();
    let date_str = session.modified.format("%Y-%m-%d").to_string();
    let dest_rel = format!("{repo_name}/{}/{}", session.source.slug(), session.id);
    let base_pct = if total == 0 {
        0.0
    } else {
        ((current - 1) as f32 / total as f32) * 100.0
    };
    let step_pct = if total == 0 {
        100.0
    } else {
        100.0 / total as f32
    };
    let emit = |on_progress: &mut F,
                frac: f32,
                stage: &str,
                deleted_path: Option<String>,
                message: String| {
        on_progress(GitBackupProgress {
            current,
            total,
            percent: (base_pct + step_pct * frac).clamp(0.0, 100.0),
            stage: stage.to_string(),
            session_id: session.id.clone(),
            session_date: date_str.clone(),
            source: session.source.label().to_string(),
            destination: dest_rel.clone(),
            bytes: session.size_bytes,
            deleted_path,
            message,
        });
    };

    emit(
        on_progress,
        0.1,
        "unpacking",
        None,
        format!(
            "[{current}/{total}] Unpacking {date_str} {} ({}) -> {dest_rel}",
            short_id,
            format_bytes(session.size_bytes)
        ),
    );

    let dest_dir = repo_dir.join(session.source.slug()).join(&session.id);
    std::fs::create_dir_all(&dest_dir)?;
    let media_dir = repo_dir.join("media");
    std::fs::create_dir_all(&media_dir)?;

    // Write session metadata file.
    std::fs::write(
        dest_dir.join("meta.json"),
        serde_json::to_string_pretty(session)?,
    )?;

    // Unpack session content (extracting base64 images to shared media/).
    if session.path.is_file() {
        let fname = session
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "transcript.jsonl".to_string());
        if session.path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            unpack_jsonl_to_disk(
                &session.path,
                &dest_dir.join(&fname),
                repo_dir,
                seen_media,
                report,
            )?;
        } else {
            std::fs::copy(&session.path, dest_dir.join(&fname))?;
        }
        let sibling_dir = session.path.with_extension("");
        if sibling_dir.is_dir() {
            copy_dir_unpacking(
                &sibling_dir,
                &dest_dir.join("sub"),
                repo_dir,
                seen_media,
                report,
            )?;
        }
    } else if session.path.is_dir() {
        copy_dir_unpacking(&session.path, &dest_dir, repo_dir, seen_media, report)?;
    }

    // Stage & commit this single session folder + any new shared media.
    run_git(repo_dir, &["add", "."])?;
    let status_out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(repo_dir)
        .output()?;
    if !String::from_utf8_lossy(&status_out.stdout)
        .trim()
        .is_empty()
    {
        let msg = format!(
            "archive({}): {} ({})",
            session.source.slug(),
            short_id,
            format_bytes(session.size_bytes)
        );
        emit(
            on_progress,
            0.4,
            "committing",
            None,
            format!("[{current}/{total}] Committing {date_str} {short_id} -> {dest_rel}"),
        );
        run_git(repo_dir, &["commit", "-m", &msg])?;
    }

    // Push & strictly verify remote HEAD matches local HEAD before any deletion!
    emit(
        on_progress,
        0.65,
        "pushing",
        None,
        format!("[{current}/{total}] Pushing {date_str} {short_id} to private repo '{repo_name}'"),
    );
    run_git(repo_dir, &["push", "-u", "origin", "HEAD"])?;
    emit(
        on_progress,
        0.8,
        "verifying",
        None,
        format!(
            "[{current}/{total}] Verifying remote HEAD for {date_str} {short_id} before delete"
        ),
    );
    let local_head = git_stdout(repo_dir, &["rev-parse", "HEAD"])?;
    let remote_line = git_stdout(repo_dir, &["ls-remote", "origin", "HEAD"])?;
    let remote_head = remote_line.split_whitespace().next().unwrap_or("");
    if local_head.is_empty() || remote_head != local_head {
        anyhow::bail!(
            "Push verification failed (local={local_head}, remote={remote_head}); local copy kept!"
        );
    }

    if delete_local {
        let target_path = session.path.display().to_string();
        emit(
            on_progress,
            0.9,
            "deleting",
            Some(target_path.clone()),
            format!(
                "[{current}/{total}] Verified! Deleting local {target_path} ({})",
                format_bytes(session.size_bytes)
            ),
        );
        if session.path.is_file() {
            std::fs::remove_file(&session.path)?;
            let sibling_dir = session.path.with_extension("");
            if sibling_dir.is_dir() {
                let _ = std::fs::remove_dir_all(&sibling_dir);
            }
        } else if session.path.is_dir() {
            std::fs::remove_dir_all(&session.path)?;
        }
        report.sessions_deleted_locally += 1;
        report.bytes_freed = report.bytes_freed.saturating_add(session.size_bytes);
    }

    emit(
        on_progress,
        1.0,
        "done",
        None,
        format!(
            "[{current}/{total}] Archived {date_str} {short_id} -> {dest_rel}{}",
            if delete_local {
                " (local deleted)"
            } else {
                " (local kept)"
            }
        ),
    );
    Ok(())
}

fn copy_dir_unpacking(
    src: &Path,
    dst: &Path,
    repo_dir: &Path,
    seen_media: &mut HashSet<String>,
    report: &mut GitBackupReport,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)?.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copy_dir_unpacking(&sp, &dp, repo_dir, seen_media, report)?;
        } else if sp.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            unpack_jsonl_to_disk(&sp, &dp, repo_dir, seen_media, report)?;
        } else {
            std::fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

fn unpack_jsonl_to_disk(
    src: &Path,
    dst: &Path,
    repo_dir: &Path,
    seen_media: &mut HashSet<String>,
    report: &mut GitBackupReport,
) -> anyhow::Result<()> {
    use std::io::{BufRead, BufReader, Write};

    let reader = BufReader::new(std::fs::File::open(src)?);
    let mut out = std::io::BufWriter::new(std::fs::File::create(dst)?);

    for line_res in reader.lines() {
        let line = line_res?;
        if line.contains("base64")
            && let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&line)
        {
            extract_disk_media(&mut val, repo_dir, seen_media, report);
            writeln!(out, "{}", serde_json::to_string(&val)?)?;
        } else {
            writeln!(out, "{line}")?;
        }
    }
    Ok(())
}

fn extract_disk_media(
    val: &mut serde_json::Value,
    repo_dir: &Path,
    seen_media: &mut HashSet<String>,
    report: &mut GitBackupReport,
) {
    use base64::Engine;
    match val {
        serde_json::Value::Object(map) => {
            let is_b64_image = map.get("type").and_then(|v| v.as_str()) == Some("image")
                && map
                    .get("source")
                    .and_then(|s| s.get("type"))
                    .and_then(|v| v.as_str())
                    == Some("base64");
            if is_b64_image
                && let Some(src) = map.get("source").and_then(|s| s.as_object())
                && let Some(data_b64) = src.get("data").and_then(|d| d.as_str())
            {
                let media_type = src
                    .get("media_type")
                    .and_then(|m| m.as_str())
                    .unwrap_or("image/png")
                    .to_string();
                let clean: String = data_b64.chars().filter(|c| !c.is_whitespace()).collect();
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&clean) {
                    let ext = match media_type.to_ascii_lowercase().as_str() {
                        "image/jpeg" | "image/jpg" => "jpg",
                        "image/webp" => "webp",
                        "image/gif" => "gif",
                        _ => "png",
                    };
                    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                    for &b in &bytes {
                        h ^= b as u64;
                        h = h.wrapping_mul(0x0100_0000_01b3);
                    }
                    let rel = format!("media/{h:016x}-{:x}.{ext}", bytes.len());
                    if seen_media.insert(rel.clone()) {
                        let _ = std::fs::write(repo_dir.join(&rel), &bytes);
                        report.unique_images_extracted += 1;
                    } else {
                        report.duplicate_images_deduped += 1;
                    }
                    map.insert("type".into(), serde_json::json!("image_ref"));
                    map.insert(
                        "source".into(),
                        serde_json::json!({
                            "type": "repo_file",
                            "media_type": media_type,
                            "path": rel,
                        }),
                    );
                    return;
                }
            }
            for v in map.values_mut() {
                extract_disk_media(v, repo_dir, seen_media, report);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr.iter_mut() {
                extract_disk_media(v, repo_dir, seen_media, report);
            }
        }
        _ => {}
    }
}

fn run_git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let out = Command::new("git").args(args).current_dir(dir).output()?;
    if !out.status.success() {
        anyhow::bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

fn git_stdout(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git").args(args).current_dir(dir).output()?;
    if !out.status.success() {
        anyhow::bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_backup_counts_without_deleting() {
        let s = UnifiedSession {
            id: "s1".into(),
            source: crate::sessions_hub::SessionSource::ClaudeCode,
            title: "demo".into(),
            project_hint: "p".into(),
            path: PathBuf::from("/nonexistent/s1.jsonl"),
            size_bytes: 4096,
            file_count: 1,
            modified: chrono::Utc::now(),
            is_dir: false,
        };
        let rep =
            backup_sessions_to_git(GitHost::GitHub, "kraut-session-archive", &[s], true, true)
                .unwrap();
        assert_eq!(rep.sessions_pushed, 1);
        assert_eq!(rep.bytes_freed, 4096);
        assert_eq!(rep.sessions_deleted_locally, 0);
    }
}
