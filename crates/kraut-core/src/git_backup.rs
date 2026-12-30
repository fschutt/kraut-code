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
    let account = combined
        .lines()
        .find_map(|l| {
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
    let out = Command::new("glab").args(["auth", "status"]).output().ok()?;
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
pub fn ensure_private_backup_repo(
    host: GitHost,
    repo_name: &str,
) -> anyhow::Result<PathBuf> {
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
    let mut report = GitBackupReport {
        host: host.label().to_string(),
        repo: repo_name.to_string(),
        ..Default::default()
    };

    if dry_run {
        report.sessions_pushed = sessions.len();
        if delete_local_after_verify {
            report.bytes_freed = sessions.iter().map(|s| s.size_bytes).sum();
        }
        return Ok(report);
    }

    let repo_dir = ensure_private_backup_repo(host, repo_name)?;
    let mut seen_media = load_existing_media_set(&repo_dir.join("media"));

    for session in sessions {
        match backup_one_session(
            &repo_dir,
            session,
            &mut seen_media,
            &mut report,
            delete_local_after_verify,
        ) {
            Ok(()) => {
                report.sessions_pushed += 1;
            }
            Err(e) => {
                report
                    .failed_sessions
                    .push((session.id.clone(), e.to_string()));
            }
        }
    }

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

fn backup_one_session(
    repo_dir: &Path,
    session: &UnifiedSession,
    seen_media: &mut HashSet<String>,
    report: &mut GitBackupReport,
    delete_local: bool,
) -> anyhow::Result<()> {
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
            copy_dir_unpacking(&sibling_dir, &dest_dir.join("sub"), repo_dir, seen_media, report)?;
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
    if !String::from_utf8_lossy(&status_out.stdout).trim().is_empty() {
        let msg = format!(
            "archive({}): {} ({})",
            session.source.slug(),
            session.id.chars().take(12).collect::<String>(),
            format_bytes(session.size_bytes)
        );
        run_git(repo_dir, &["commit", "-m", &msg])?;
    }

    // Push & strictly verify remote HEAD matches local HEAD before any deletion!
    run_git(repo_dir, &["push", "-u", "origin", "HEAD"])?;
    let local_head = git_stdout(repo_dir, &["rev-parse", "HEAD"])?;
    let remote_line = git_stdout(repo_dir, &["ls-remote", "origin", "HEAD"])?;
    let remote_head = remote_line.split_whitespace().next().unwrap_or("");
    if local_head.is_empty() || remote_head != local_head {
        anyhow::bail!(
            "Push verification failed (local={local_head}, remote={remote_head}); local copy kept!"
        );
    }

    if delete_local {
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
    use base64::Engine;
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
    let _ = base64::engine::general_purpose::STANDARD;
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
        let rep = backup_sessions_to_git(
            GitHost::GitHub,
            "kraut-session-archive",
            &[s],
            true,
            true,
        )
        .unwrap();
        assert_eq!(rep.sessions_pushed, 1);
        assert_eq!(rep.bytes_freed, 4096);
        assert_eq!(rep.sessions_deleted_locally, 0);
    }
}
