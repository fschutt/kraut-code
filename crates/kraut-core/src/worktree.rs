use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

/// Metadata for a git worktree managed under `<repo-root>/.kraut/worktrees/<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub name: String,
    pub path: PathBuf,
    pub branch: String,
}

/// Creates a git worktree inside `<repo-root>/.kraut/worktrees/<name>`.
///
/// - When `name` is `None` or blank, generates a short `kraut-<6hex>` name.
/// - When `on_branch` is provided, checks out that existing branch in the worktree.
/// - Otherwise creates a new branch `kraut/<name>` starting from `base_ref` (or `HEAD`).
pub fn create_worktree(
    repo_cwd: &Path,
    name: Option<&str>,
    base_ref: Option<&str>,
    on_branch: Option<&str>,
) -> anyhow::Result<WorktreeInfo> {
    let repo_root = resolve_repo_root(repo_cwd)?;
    let wt_name = match name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => {
            validate_worktree_name(custom)?;
            custom.to_string()
        }
        None => format!("kraut-{}", &Uuid::new_v4().simple().to_string()[..6]),
    };

    let parent_dir = repo_root.join(".kraut").join("worktrees");
    fs::create_dir_all(&parent_dir).with_context(|| {
        format!(
            "failed to create worktree directory '{}'",
            parent_dir.display()
        )
    })?;

    let wt_path = parent_dir.join(&wt_name);
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&repo_root).args(["worktree", "add"]);

    let branch = if let Some(existing) = on_branch.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg(&wt_path).arg(existing);
        existing.to_string()
    } else {
        let new_branch = format!("kraut/{wt_name}");
        cmd.args(["-b", &new_branch]).arg(&wt_path);
        if let Some(base) = base_ref.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg(base);
        }
        new_branch
    };

    let output = cmd
        .output()
        .with_context(|| format!("failed to run `git worktree add` for '{wt_name}'"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "git worktree add failed for '{}': {}",
            wt_name,
            stderr.trim()
        );
    }

    let resolved_path = fs::canonicalize(&wt_path).unwrap_or(wt_path);
    Ok(WorktreeInfo {
        name: wt_name,
        path: resolved_path,
        branch,
    })
}

/// Removes a git worktree directory.
///
/// Refuses to remove a dirty worktree (via `git status --porcelain`) unless `force` is `true`.
pub fn remove_worktree(worktree_path: &Path, force: bool) -> anyhow::Result<()> {
    if !worktree_path.exists() {
        bail!("worktree path '{}' does not exist", worktree_path.display());
    }

    if !force {
        let status_out = Command::new("git")
            .arg("-C")
            .arg(worktree_path)
            .args(["status", "--porcelain"])
            .output()
            .with_context(|| {
                format!(
                    "failed to check git status in worktree '{}'",
                    worktree_path.display()
                )
            })?;
        if !status_out.status.success() {
            let stderr = String::from_utf8_lossy(&status_out.stderr);
            bail!(
                "git status failed in '{}': {}",
                worktree_path.display(),
                stderr.trim()
            );
        }
        let porcelain = String::from_utf8_lossy(&status_out.stdout);
        if !porcelain.trim().is_empty() {
            bail!(
                "worktree '{}' has uncommitted changes; pass force to remove it",
                worktree_path.display()
            );
        }
    }

    let common_dir = resolve_git_common_dir(worktree_path)?;
    let mut cmd = Command::new("git");
    cmd.arg("--git-dir")
        .arg(&common_dir)
        .args(["worktree", "remove"]);
    if force {
        cmd.arg("--force");
    }
    cmd.arg(worktree_path);

    let output = cmd.output().with_context(|| {
        format!(
            "failed to run `git worktree remove` for '{}'",
            worktree_path.display()
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "git worktree remove failed for '{}': {}",
            worktree_path.display(),
            stderr.trim()
        );
    }

    Ok(())
}

/// Launches `command` inside a new tmux session rooted at `cwd`.
///
/// Uses iTerm2 control mode (`tmux -CC`) when `!classic` and `TERM_PROGRAM == "iTerm.app"`;
/// otherwise uses classic detached mode (`tmux new-session -d -s <name> -c <cwd> ...`).
pub fn launch_in_tmux(
    session_name: &str,
    cwd: &Path,
    command: &[String],
    classic: bool,
) -> anyhow::Result<()> {
    let session = session_name.trim();
    if session.is_empty() {
        bail!("tmux session name must not be empty");
    }
    if command.is_empty() {
        bail!("tmux command must not be empty");
    }

    ensure_tmux_available()?;

    let term_program = std::env::var("TERM_PROGRAM").ok();
    let args = build_tmux_args(session, cwd, command, classic, term_program.as_deref());

    let output = Command::new("tmux")
        .args(&args)
        .output()
        .with_context(|| format!("failed to invoke tmux for session '{session}'"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "tmux failed to start session '{session}': {}",
            stderr.trim()
        );
    }
    Ok(())
}

/// Extracts a normalized PR session hint from a PR number or GitHub PR URL for `--from-pr`.
///
/// - Bare numbers like `"42"` or `"#42"` yield `Some("pr-42")`.
/// - GitHub PR URLs like `"https://github.com/owner/repo/pull/42/files"` yield `Some("owner/repo#42")`.
pub fn detect_pr_session_hint(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    let numeric_candidate = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !numeric_candidate.is_empty() && numeric_candidate.chars().all(|c| c.is_ascii_digit()) {
        let pr_num: u64 = numeric_candidate.parse().ok()?;
        if pr_num > 0 {
            return Some(format!("pr-{pr_num}"));
        }
        return None;
    }

    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let without_www = without_scheme
        .strip_prefix("www.")
        .unwrap_or(without_scheme);
    let path = without_www.strip_prefix("github.com/")?;

    // Strip query string and fragment before splitting path segments.
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let mut parts = path.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    let kind = parts.next()?;
    if kind != "pull" {
        return None;
    }
    let number_part = parts.next()?;
    if !number_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let pr_num: u64 = number_part.parse().ok()?;
    if pr_num == 0 {
        return None;
    }

    Some(format!("{owner}/{repo}#{pr_num}"))
}

fn validate_worktree_name(name: &str) -> anyhow::Result<()> {
    if name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        bail!("invalid worktree name '{name}': must be a single path segment");
    }
    Ok(())
}

fn resolve_repo_root(cwd: &Path) -> anyhow::Result<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .with_context(|| format!("failed to run git in '{}'", cwd.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "not inside a git repository at '{}': {}",
            cwd.display(),
            stderr.trim()
        );
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if root.is_empty() {
        bail!(
            "git returned an empty repository root for '{}'",
            cwd.display()
        );
    }
    Ok(PathBuf::from(root))
}

fn resolve_git_common_dir(worktree_path: &Path) -> anyhow::Result<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["rev-parse", "--git-common-dir"])
        .output()
        .with_context(|| {
            format!(
                "failed to resolve git common dir for '{}'",
                worktree_path.display()
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "failed to resolve git common dir for '{}': {}",
            worktree_path.display(),
            stderr.trim()
        );
    }
    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let dir = PathBuf::from(raw);
    let abs = if dir.is_absolute() {
        dir
    } else {
        worktree_path.join(dir)
    };
    let resolved = fs::canonicalize(&abs).unwrap_or(abs);
    Ok(strip_windows_verbatim(resolved))
}

fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

fn ensure_tmux_available() -> anyhow::Result<()> {
    #[cfg(windows)]
    let checker = "where";
    #[cfg(not(windows))]
    let checker = "which";

    let output = Command::new(checker)
        .arg("tmux")
        .output()
        .with_context(|| format!("failed to run `{checker} tmux`"))?;
    if !output.status.success() {
        bail!("tmux is not installed or not found on PATH");
    }
    Ok(())
}

fn build_tmux_args(
    session_name: &str,
    cwd: &Path,
    command: &[String],
    classic: bool,
    term_program: Option<&str>,
) -> Vec<String> {
    let use_cc = !classic && term_program == Some("iTerm.app");
    let mut args = Vec::with_capacity(command.len() + 7);
    if use_cc {
        args.push("-CC".to_string());
    }
    args.push("new-session".to_string());
    args.push("-d".to_string());
    args.push("-s".to_string());
    args.push(session_name.to_string());
    args.push("-c".to_string());
    args.push(cwd.display().to_string());
    args.extend(command.iter().cloned());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_temp_git_repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kraut-wt-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp repo dir");

        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.email", "test@example.com"]);
        run_git(&dir, &["config", "user.name", "Test User"]);
        fs::write(dir.join("README.md"), "hello\n").expect("write README");
        run_git(&dir, &["add", "README.md"]);
        run_git(&dir, &["commit", "-m", "init"]);

        dir
    }

    fn run_git(cwd: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn create_and_remove_worktree_lifecycle() {
        let repo = init_temp_git_repo();

        // Named worktree on new branch.
        let wt = create_worktree(&repo, Some("feature-x"), Some("HEAD"), None)
            .expect("create named worktree");
        assert_eq!(wt.name, "feature-x");
        assert_eq!(wt.branch, "kraut/feature-x");
        assert!(wt.path.ends_with(".kraut/worktrees/feature-x"));
        assert!(wt.path.join("README.md").exists());

        // Dirty worktree refuses non-forced removal.
        fs::write(wt.path.join("dirty.txt"), "uncommitted\n").expect("write dirty file");
        let err = remove_worktree(&wt.path, false).expect_err("dirty worktree should fail");
        assert!(err.to_string().contains("uncommitted changes"));

        // Forced removal succeeds.
        remove_worktree(&wt.path, true).expect("force remove dirty worktree");
        assert!(!wt.path.exists());

        // Auto-named worktree with clean removal.
        let auto_wt = create_worktree(&repo, None, None, None).expect("create auto worktree");
        assert!(auto_wt.name.starts_with("kraut-"));
        assert_eq!(auto_wt.name.len(), 12);
        assert!(auto_wt.path.exists());
        remove_worktree(&auto_wt.path, false).expect("remove clean worktree");
        assert!(!auto_wt.path.exists());

        // Attach existing branch via `on_branch`.
        run_git(&repo, &["branch", "existing-branch"]);
        let branch_wt = create_worktree(&repo, Some("on-existing"), None, Some("existing-branch"))
            .expect("create worktree on existing branch");
        assert_eq!(branch_wt.branch, "existing-branch");
        assert!(branch_wt.path.exists());
        remove_worktree(&branch_wt.path, false).expect("remove existing-branch worktree");
        assert!(!branch_wt.path.exists());

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn reject_invalid_worktree_names() {
        let repo = init_temp_git_repo();
        assert!(create_worktree(&repo, Some("../escape"), None, None).is_err());
        assert!(create_worktree(&repo, Some("a/b"), None, None).is_err());
        assert!(create_worktree(&repo, Some("."), None, None).is_err());
        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn build_tmux_args_respects_classic_and_iterm() {
        let cmd = vec!["kraut".to_string(), "--resume".to_string()];
        let cwd = Path::new("/tmp/project");

        let cc_args = build_tmux_args("sess", cwd, &cmd, false, Some("iTerm.app"));
        assert_eq!(
            cc_args,
            vec![
                "-CC",
                "new-session",
                "-d",
                "-s",
                "sess",
                "-c",
                "/tmp/project",
                "kraut",
                "--resume"
            ]
        );

        let classic_override = build_tmux_args("sess", cwd, &cmd, true, Some("iTerm.app"));
        assert_eq!(
            classic_override,
            vec![
                "new-session",
                "-d",
                "-s",
                "sess",
                "-c",
                "/tmp/project",
                "kraut",
                "--resume"
            ]
        );

        let non_iterm = build_tmux_args("sess", cwd, &cmd, false, Some("Apple_Terminal"));
        assert_eq!(non_iterm[0], "new-session");
    }

    #[test]
    fn detect_pr_session_hint_parses_numbers_and_urls() {
        assert_eq!(detect_pr_session_hint("42"), Some("pr-42".to_string()));
        assert_eq!(detect_pr_session_hint("#42"), Some("pr-42".to_string()));
        assert_eq!(detect_pr_session_hint("  108 "), Some("pr-108".to_string()));
        assert_eq!(
            detect_pr_session_hint("https://github.com/fschutt/kraut-code/pull/77"),
            Some("fschutt/kraut-code#77".to_string())
        );
        assert_eq!(
            detect_pr_session_hint("https://github.com/fschutt/kraut-code/pull/77/files?w=1#diff"),
            Some("fschutt/kraut-code#77".to_string())
        );
        assert_eq!(
            detect_pr_session_hint("http://www.github.com/org/repo/pull/9"),
            Some("org/repo#9".to_string())
        );
        assert_eq!(
            detect_pr_session_hint("github.com/org/repo/pull/12"),
            Some("org/repo#12".to_string())
        );

        assert_eq!(detect_pr_session_hint(""), None);
        assert_eq!(detect_pr_session_hint("0"), None);
        assert_eq!(detect_pr_session_hint("not-a-pr"), None);
        assert_eq!(
            detect_pr_session_hint("https://github.com/fschutt/kraut-code/issues/77"),
            None
        );
        assert_eq!(
            detect_pr_session_hint("https://github.com/fschutt/kraut-code/pull/abc"),
            None
        );
        assert_eq!(
            detect_pr_session_hint("https://gitlab.com/fschutt/kraut-code/pull/77"),
            None
        );
    }
}
