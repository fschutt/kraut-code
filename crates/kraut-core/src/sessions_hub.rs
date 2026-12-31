use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSource {
    ClaudeCode,
    Antigravity,
    GeminiCli,
    Codex,
    OpenCode,
    Kimi,
}

impl SessionSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude / Kraut",
            Self::Antigravity => "Antigravity",
            Self::GeminiCli => "Gemini CLI",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Kimi => "Kimi",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Antigravity => "antigravity",
            Self::GeminiCli => "gemini",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Kimi => "kimi",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedSession {
    pub id: String,
    pub source: SessionSource,
    pub title: String,
    pub project_hint: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: usize,
    pub modified: DateTime<Utc>,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskOverview {
    pub total_bytes: u64,
    pub total_sessions: usize,
    pub by_source: BTreeMap<String, (usize, u64)>,
}

/// Format byte counts cleanly (`B`, `KB`, `MB`, `GB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn is_temp_media_storage(path: &Path) -> bool {
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("tempmediaStorage"))
    {
        return true;
    }
    path.components().any(|c| {
        matches!(
            c,
            std::path::Component::Normal(name)
                if name.to_str().is_some_and(|n| n.eq_ignore_ascii_case("tempmediaStorage"))
        )
    })
}

/// Compute recursive size and file count for a file or directory.
pub fn path_disk_usage(path: &Path) -> (u64, usize) {
    if is_temp_media_storage(path) {
        return (0, 0);
    }
    if path.is_file() {
        let sz = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        return (sz, 1);
    }
    if !path.is_dir() {
        return (0, 0);
    }
    let mut total = 0u64;
    let mut count = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if is_temp_media_storage(&dir) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if is_temp_media_storage(&p) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_file() {
                total = total.saturating_add(meta.len());
                count += 1;
            } else if ft.is_dir() {
                stack.push(p);
            }
        }
    }
    (total, count)
}

fn modified_utc(path: &Path) -> DateTime<Utc> {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
}

/// Scan all known local AI coding agent session stores on this machine.
pub fn scan_all_sessions() -> Vec<UnifiedSession> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    scan_claude_projects(&home.join(".claude").join("projects"), &mut out);
    scan_antigravity(
        &home.join(".gemini").join("antigravity").join("brain"),
        &mut out,
    );
    scan_gemini_cli(&home.join(".gemini").join("tmp"), &mut out);
    scan_codex(&home.join(".codex").join("sessions"), &mut out);
    scan_opencode(
        &home.join(".local").join("share").join("opencode"),
        &mut out,
    );
    if let Some(data_dir) = dirs::data_dir() {
        scan_opencode_desktop(&data_dir.join("ai.opencode.desktop"), &mut out);
        scan_kimi_desktop(&data_dir.join("kimi-desktop"), &mut out);
    }
    scan_kimi_cli(&home.join(".kimi").join("sessions"), &mut out);
    scan_kimi_cli(
        &home
            .join(".local")
            .join("share")
            .join("kimi")
            .join("sessions"),
        &mut out,
    );

    // Largest or newest first? Newest first in sidebar feels natural; disk overview sorts by size.
    out.retain(|s| !is_temp_media_storage(&s.path));
    out.sort_by_key(|a| std::cmp::Reverse(a.modified));
    out
}

/// Parses an ISO calendar date (`YYYY-MM-DD`) into UTC start- or end-of-day.
pub fn parse_iso_date_utc(s: &str, end_of_day: bool) -> Option<DateTime<Utc>> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let date = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").ok()?;
    let time = if end_of_day {
        chrono::NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999)?
    } else {
        chrono::NaiveTime::from_hms_opt(0, 0, 0)?
    };
    Some(DateTime::<Utc>::from_naive_utc_and_offset(
        date.and_time(time),
        Utc,
    ))
}

/// Filters sessions by optional inclusive UTC date bounds and sorts **oldest first**
/// so archiving always drains the oldest conversations before newer ones.
pub fn filter_and_sort_oldest_first(
    sessions: &[UnifiedSession],
    from_date: Option<DateTime<Utc>>,
    to_date: Option<DateTime<Utc>>,
) -> Vec<UnifiedSession> {
    let mut out: Vec<UnifiedSession> = sessions
        .iter()
        .filter(|s| from_date.is_none_or(|f| s.modified >= f))
        .filter(|s| to_date.is_none_or(|t| s.modified <= t))
        .cloned()
        .collect();
    out.sort_by_key(|s| (s.modified, s.id.clone()));
    out
}

pub fn compute_disk_overview(sessions: &[UnifiedSession]) -> DiskOverview {
    let mut ov = DiskOverview::default();
    for s in sessions {
        ov.total_bytes = ov.total_bytes.saturating_add(s.size_bytes);
        ov.total_sessions += 1;
        let e = ov
            .by_source
            .entry(s.source.label().to_string())
            .or_insert((0, 0));
        e.0 += 1;
        e.1 = e.1.saturating_add(s.size_bytes);
    }
    ov
}

fn scan_claude_projects(root: &Path, out: &mut Vec<UnifiedSession>) {
    let Ok(projects) = std::fs::read_dir(root) else {
        return;
    };
    for proj in projects.flatten() {
        let proj_path = proj.path();
        if !proj_path.is_dir() || is_temp_media_storage(&proj_path) {
            continue;
        }
        let proj_name = proj.file_name().to_string_lossy().to_string();
        if proj_name.eq_ignore_ascii_case("tempmediaStorage") {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&proj_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_temp_media_storage(&p) || p.extension().and_then(|e| e.to_str()) != Some("jsonl")
            {
                continue;
            }
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let (mut size, mut files) = path_disk_usage(&p);
            // Include sibling subagents/ folder if present (matches Claude Code layout).
            let sub_dir = proj_path.join(&id);
            if sub_dir.is_dir() {
                let (ss, sf) = path_disk_usage(&sub_dir);
                size = size.saturating_add(ss);
                files += sf;
            }
            let title = extract_jsonl_preview(&p).unwrap_or_else(|| id.chars().take(12).collect());
            out.push(UnifiedSession {
                id,
                source: SessionSource::ClaudeCode,
                title,
                project_hint: proj_name.replace('-', "/"),
                modified: modified_utc(&p),
                size_bytes: size,
                file_count: files,
                path: p,
                is_dir: false,
            });
        }
    }
}

fn scan_antigravity(root: &Path, out: &mut Vec<UnifiedSession>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        if id.starts_with('.')
            || id.eq_ignore_ascii_case("tempmediaStorage")
            || is_temp_media_storage(&p)
        {
            continue;
        }
        let (size, files) = path_disk_usage(&p);
        let transcript = p.join(".system_generated/logs/transcript.jsonl");
        let title = if transcript.is_file() {
            extract_jsonl_preview(&transcript).unwrap_or_else(|| id.chars().take(12).collect())
        } else {
            id.chars().take(12).collect()
        };
        out.push(UnifiedSession {
            id,
            source: SessionSource::Antigravity,
            title,
            project_hint: "antigravity".to_string(),
            modified: modified_utc(&p),
            size_bytes: size,
            file_count: files,
            path: p,
            is_dir: true,
        });
    }
}

fn scan_gemini_cli(root: &Path, out: &mut Vec<UnifiedSession>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() || is_temp_media_storage(&p) {
            continue;
        }
        let (size, files) = path_disk_usage(&p);
        if size == 0 {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        out.push(UnifiedSession {
            id: id.clone(),
            source: SessionSource::GeminiCli,
            title: id.chars().take(18).collect(),
            project_hint: "gemini-cli".to_string(),
            modified: modified_utc(&p),
            size_bytes: size,
            file_count: files,
            path: p,
            is_dir: true,
        });
    }
}

fn scan_codex(root: &Path, out: &mut Vec<UnifiedSession>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if is_temp_media_storage(&p) {
            continue;
        }
        let (size, files) = path_disk_usage(&p);
        if size == 0 {
            continue;
        }
        let id = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        out.push(UnifiedSession {
            id: id.clone(),
            source: SessionSource::Codex,
            title: id.chars().take(24).collect(),
            project_hint: "codex".to_string(),
            modified: modified_utc(&p),
            size_bytes: size,
            file_count: files,
            is_dir: p.is_dir(),
            path: p,
        });
    }
}

fn is_sqlite_file(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("db" | "sqlite" | "sqlite3")
    )
}

fn sqlite_companion_paths(db_path: &Path) -> Vec<PathBuf> {
    let base = db_path.as_os_str();
    let mut out = Vec::new();
    for suffix in ["-wal", "-shm"] {
        let mut p = base.to_os_string();
        p.push(suffix);
        let path = PathBuf::from(p);
        if path.is_file() {
            out.push(path);
        }
    }
    out
}

fn sqlite_bundle_disk_usage(db_path: &Path) -> (u64, usize) {
    let (mut size, mut files) = path_disk_usage(db_path);
    for companion in sqlite_companion_paths(db_path) {
        let (cs, cf) = path_disk_usage(&companion);
        size = size.saturating_add(cs);
        files += cf;
    }
    (size, files)
}

fn push_sqlite_entry(
    out: &mut Vec<UnifiedSession>,
    source: SessionSource,
    db_path: PathBuf,
    id: &str,
    title: &str,
    project_hint: &str,
) {
    if !db_path.is_file() {
        return;
    }
    let (size, files) = sqlite_bundle_disk_usage(&db_path);
    if size == 0 {
        return;
    }
    out.push(UnifiedSession {
        id: id.to_string(),
        source,
        title: title.to_string(),
        project_hint: project_hint.to_string(),
        modified: modified_utc(&db_path),
        size_bytes: size,
        file_count: files,
        path: db_path,
        is_dir: false,
    });
}

fn scan_opencode(root: &Path, out: &mut Vec<UnifiedSession>) {
    if !root.is_dir() {
        return;
    }

    // Legacy JSON session layout (`storage/session/*`).
    let storage = root.join("storage").join("session");
    if storage.is_dir()
        && let Ok(entries) = std::fs::read_dir(&storage)
    {
        for entry in entries.flatten() {
            let p = entry.path();
            if is_temp_media_storage(&p) {
                continue;
            }
            let (size, files) = path_disk_usage(&p);
            if size == 0 {
                continue;
            }
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            out.push(UnifiedSession {
                id: id.clone(),
                source: SessionSource::OpenCode,
                title: id.chars().take(24).collect(),
                project_hint: "opencode".to_string(),
                modified: modified_utc(&p),
                size_bytes: size,
                file_count: files,
                is_dir: p.is_dir(),
                path: p,
            });
        }
    }

    // Modern SQLite session database (`opencode.db` + optional `-wal`/`-shm`).
    push_sqlite_entry(
        out,
        SessionSource::OpenCode,
        root.join("opencode.db"),
        "opencode-db",
        "opencode.db (SQLite session store)",
        "opencode",
    );

    // Subdirectories that hold project snapshots, agent worktrees, shell logs, and CLI logs.
    scan_opencode_subdir(root, "worktree", "worktree", out);
    scan_opencode_subdir(root, "snapshot", "snapshot", out);
    scan_opencode_subdir(root, "shell", "shell logs", out);

    let log_dir = root.join("log");
    if log_dir.is_dir() {
        let (size, files) = path_disk_usage(&log_dir);
        if size > 0 {
            out.push(UnifiedSession {
                id: "opencode-logs".to_string(),
                source: SessionSource::OpenCode,
                title: "logs".to_string(),
                project_hint: "opencode/log".to_string(),
                modified: modified_utc(&log_dir),
                size_bytes: size,
                file_count: files,
                path: log_dir,
                is_dir: true,
            });
        }
    }
}

fn scan_opencode_subdir(root: &Path, subdir: &str, label: &str, out: &mut Vec<UnifiedSession>) {
    let dir = root.join(subdir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if is_temp_media_storage(&p) {
            continue;
        }
        let (size, files) = path_disk_usage(&p);
        if size == 0 {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.eq_ignore_ascii_case("tempmediaStorage") {
            continue;
        }
        let short: String = name.chars().take(12).collect();
        out.push(UnifiedSession {
            id: format!("{subdir}-{short}"),
            source: SessionSource::OpenCode,
            title: format!("{label} {short}"),
            project_hint: format!("opencode/{subdir}"),
            modified: modified_utc(&p),
            size_bytes: size,
            file_count: files,
            is_dir: p.is_dir(),
            path: p,
        });
    }
}

fn scan_opencode_desktop(root: &Path, out: &mut Vec<UnifiedSession>) {
    if !root.is_dir() {
        return;
    }
    push_sqlite_entry(
        out,
        SessionSource::OpenCode,
        root.join("drafts.sqlite"),
        "opencode-desktop-drafts",
        "drafts.sqlite (OpenCode Desktop)",
        "opencode-desktop",
    );
}

fn scan_kimi_cli(root: &Path, out: &mut Vec<UnifiedSession>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if is_temp_media_storage(&p) {
            continue;
        }
        let (size, files) = path_disk_usage(&p);
        if size == 0 {
            continue;
        }
        let id = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if id.starts_with('.') {
            continue;
        }
        let title = if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            extract_jsonl_preview(&p).unwrap_or_else(|| id.chars().take(24).collect())
        } else {
            id.chars().take(24).collect()
        };
        out.push(UnifiedSession {
            id,
            source: SessionSource::Kimi,
            title,
            project_hint: "kimi".to_string(),
            modified: modified_utc(&p),
            size_bytes: size,
            file_count: files,
            is_dir: p.is_dir(),
            path: p,
        });
    }
}

fn scan_kimi_desktop(root: &Path, out: &mut Vec<UnifiedSession>) {
    if !root.is_dir() {
        return;
    }
    // Deliberately skip `bridge-store/` (contains `token-store.json`), `Cookies`,
    // `kimi-code-key.json`, `byok-providers.json`, and the 400MB+ `runtime/` bundle.
    let agent_dir = root.join("kimi-agent");
    if agent_dir.is_dir() {
        let (size, files) = path_disk_usage(&agent_dir);
        if size > 0 {
            out.push(UnifiedSession {
                id: "kimi-desktop-agent".to_string(),
                source: SessionSource::Kimi,
                title: "kimi-agent state & recovery DB".to_string(),
                project_hint: "kimi-desktop/kimi-agent".to_string(),
                modified: modified_utc(&agent_dir),
                size_bytes: size,
                file_count: files,
                path: agent_dir,
                is_dir: true,
            });
        }
    }

    let history_dir = root.join("file-history");
    if history_dir.is_dir() {
        let (size, files) = path_disk_usage(&history_dir);
        if size > 0 {
            out.push(UnifiedSession {
                id: "kimi-desktop-history".to_string(),
                source: SessionSource::Kimi,
                title: "file-history (catalog.sqlite & snapshots)".to_string(),
                project_hint: "kimi-desktop/file-history".to_string(),
                modified: modified_utc(&history_dir),
                size_bytes: size,
                file_count: files,
                path: history_dir,
                is_dir: true,
            });
        }
    }

    let logs_dir = root.join("daimon-share").join("daimon").join("logs");
    if logs_dir.is_dir() {
        let (size, files) = path_disk_usage(&logs_dir);
        if size > 0 {
            out.push(UnifiedSession {
                id: "kimi-desktop-logs".to_string(),
                source: SessionSource::Kimi,
                title: "daimon event logs".to_string(),
                project_hint: "kimi-desktop/logs".to_string(),
                modified: modified_utc(&logs_dir),
                size_bytes: size,
                file_count: files,
                path: logs_dir,
                is_dir: true,
            });
        }
    }
}

fn extract_jsonl_preview(path: &Path) -> Option<String> {
    use std::io::{BufRead, BufReader};
    let file = std::fs::File::open(path).ok()?;
    let reader = BufReader::new(file);
    for line in reader.lines().take(25).flatten() {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
            let text = val
                .pointer("/message/content")
                .and_then(|c| {
                    if let Some(s) = c.as_str() {
                        Some(s.to_string())
                    } else if let Some(arr) = c.as_array() {
                        arr.iter().find_map(|b| {
                            b.get("text").and_then(|t| t.as_str()).map(str::to_string)
                        })
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    val.get("content")
                        .and_then(|c| c.as_str())
                        .map(str::to_string)
                });
            if let Some(t) = text {
                let clean: String = t.trim().replace('\n', " ").chars().take(64).collect();
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

/// Detect common Google Drive sync folders on macOS/Linux/Windows for easy backup destination.
pub fn default_archive_dir() -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        let cloud_storage = home.join("Library/CloudStorage");
        if cloud_storage.is_dir()
            && let Ok(rd) = std::fs::read_dir(&cloud_storage)
        {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("GoogleDrive-") {
                    let gdrive = e.path().join("My Drive").join("kraut-archives");
                    if e.path().join("My Drive").is_dir() {
                        return gdrive;
                    }
                }
            }
        }
        return home.join(".kraut").join("archives");
    }
    PathBuf::from(".kraut/archives")
}

/// A single parsed block from a local AI coding session transcript.
#[derive(Debug, Clone)]
pub enum ParsedSessionBlock {
    Turn {
        role: String,
        markdown: String,
    },
    Thinking(String),
    ToolCall {
        name: String,
        summary: String,
    },
    ToolResult {
        output: String,
        is_error: bool,
    },
    Image {
        media_type: String,
        bytes: Vec<u8>,
        size_bytes: usize,
    },
    ImagePlaceholder {
        media_type: String,
        size_bytes: usize,
        note: String,
    },
    Note(String),
}

/// Structured preview of a session safe to render for huge base64-heavy transcripts.
#[derive(Debug, Clone, Default)]
pub struct ParsedSessionPreview {
    pub blocks: Vec<ParsedSessionBlock>,
    pub truncated: bool,
    pub total_images_seen: usize,
    pub decoded_images: usize,
}

const MAX_PREVIEW_LINE_BYTES: usize = 12 * 1024 * 1024;
const MAX_DECODED_IMAGE_BYTES: usize = 6 * 1024 * 1024;

/// Streams a session file (bounded memory, never loads huge JSONL blobs into RAM)
/// into structured Markdown turns and decoded inline base64 images.
pub fn read_session_parsed(
    session: &UnifiedSession,
    max_turns: usize,
    max_images: usize,
) -> ParsedSessionPreview {
    use std::io::{BufRead, BufReader};

    let target = if session.is_dir {
        let ant = session.path.join(".system_generated/logs/transcript.jsonl");
        if ant.is_file() {
            ant
        } else {
            return ParsedSessionPreview {
                blocks: vec![ParsedSessionBlock::Note(format!(
                    "{} session ({})\nPath: {}\nSize: {} ({} file(s))\nModified: {}",
                    session.source.label(),
                    session.id,
                    session.path.display(),
                    format_bytes(session.size_bytes),
                    session.file_count,
                    session.modified.format("%Y-%m-%d %H:%M UTC")
                ))],
                ..Default::default()
            };
        }
    } else {
        session.path.clone()
    };

    if !session.is_dir && is_sqlite_file(&target) {
        let companions = sqlite_companion_paths(&target);
        let companion_note = if companions.is_empty() {
            String::new()
        } else {
            let names: Vec<String> = companions
                .iter()
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .collect();
            format!("\nWAL/SHM companions: {}", names.join(", "))
        };
        return ParsedSessionPreview {
            blocks: vec![ParsedSessionBlock::Note(format!(
                "{} SQLite database ({})\nPath: {}\nSize: {} ({} file(s)){}\nModified: {}",
                session.source.label(),
                session.id,
                session.path.display(),
                format_bytes(session.size_bytes),
                session.file_count,
                companion_note,
                session.modified.format("%Y-%m-%d %H:%M UTC")
            ))],
            ..Default::default()
        };
    }

    let Ok(file) = std::fs::File::open(&target) else {
        return ParsedSessionPreview {
            blocks: vec![ParsedSessionBlock::Note(format!(
                "Unable to open {}",
                target.display()
            ))],
            ..Default::default()
        };
    };

    let mut preview = ParsedSessionPreview::default();
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut turns_seen = 0usize;

    loop {
        buf.clear();
        let Ok(n) = reader.read_until(b'\n', &mut buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        if buf.len() > MAX_PREVIEW_LINE_BYTES {
            preview.blocks.push(ParsedSessionBlock::Note(format!(
                "Skipped oversized line ({})",
                format_bytes(buf.len() as u64)
            )));
            continue;
        }
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let before = preview.blocks.len();
            parse_json_entry_into_blocks(&val, max_images, &mut preview);
            if preview.blocks.len() > before {
                turns_seen += 1;
            }
        } else if !trimmed.starts_with('{') {
            preview.blocks.push(ParsedSessionBlock::Turn {
                role: "note".to_string(),
                markdown: trimmed.chars().take(4_000).collect(),
            });
            turns_seen += 1;
        }

        if turns_seen >= max_turns {
            preview.truncated = true;
            break;
        }
    }

    if preview.blocks.is_empty() {
        preview.blocks.push(ParsedSessionBlock::Note(format!(
            "No readable turns found in {} ({})",
            target.display(),
            format_bytes(session.size_bytes)
        )));
    }
    preview
}

fn parse_json_entry_into_blocks(
    val: &serde_json::Value,
    max_images: usize,
    preview: &mut ParsedSessionPreview,
) {
    let role = val
        .pointer("/message/role")
        .or_else(|| val.get("role"))
        .or_else(|| val.get("type"))
        .and_then(|r| r.as_str())
        .unwrap_or("entry");
    if matches!(
        role,
        "file-history-snapshot" | "queue-operation" | "summary"
    ) {
        if let Some(sum) = val.get("summary").and_then(|s| s.as_str()) {
            preview
                .blocks
                .push(ParsedSessionBlock::Note(format!("Summary: {sum}")));
        }
        return;
    }

    if let Some(content) = val
        .pointer("/message/content")
        .or_else(|| val.get("content"))
    {
        match content {
            serde_json::Value::String(s) => {
                let text = s.trim();
                if !text.is_empty() {
                    if let Some(img) = try_extract_data_uri_image(text) {
                        push_image_block(
                            img.media_type,
                            img.bytes,
                            img.size_bytes,
                            img.note,
                            max_images,
                            preview,
                        );
                    } else {
                        preview.blocks.push(ParsedSessionBlock::Turn {
                            role: role.to_string(),
                            markdown: text.chars().take(8_000).collect(),
                        });
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    let kind = item.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    match kind {
                        "text" => {
                            if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                                let cleaned = t.trim();
                                if !cleaned.is_empty() {
                                    preview.blocks.push(ParsedSessionBlock::Turn {
                                        role: role.to_string(),
                                        markdown: cleaned.chars().take(8_000).collect(),
                                    });
                                }
                            }
                        }
                        "thinking" => {
                            if let Some(t) = item.get("thinking").and_then(|t| t.as_str()) {
                                let cleaned = t.trim();
                                if !cleaned.is_empty() {
                                    preview.blocks.push(ParsedSessionBlock::Thinking(
                                        cleaned.chars().take(2_000).collect(),
                                    ));
                                }
                            }
                        }
                        "tool_use" => {
                            let name = item
                                .get("name")
                                .and_then(|n| n.as_str())
                                .unwrap_or("Tool")
                                .to_string();
                            let summary = item
                                .get("input")
                                .map(|inp| inp.to_string().chars().take(160).collect::<String>())
                                .unwrap_or_default();
                            preview
                                .blocks
                                .push(ParsedSessionBlock::ToolCall { name, summary });
                        }
                        "tool_result" => {
                            let is_error = item
                                .get("is_error")
                                .and_then(|b| b.as_bool())
                                .unwrap_or(false);
                            if let Some(sub) = item.get("content") {
                                if let Some(arr) = sub.as_array() {
                                    let mut parts = Vec::new();
                                    for b in arr {
                                        if b.get("type").and_then(|t| t.as_str()) == Some("image") {
                                            extract_image_object(b, max_images, preview);
                                        } else if let Some(t) =
                                            b.get("text").and_then(|t| t.as_str())
                                        {
                                            parts.push(t.to_string());
                                        }
                                    }
                                    let joined = parts.join("\n");
                                    if !joined.trim().is_empty() {
                                        preview.blocks.push(ParsedSessionBlock::ToolResult {
                                            output: joined.chars().take(1_500).collect(),
                                            is_error,
                                        });
                                    }
                                } else if let Some(s) = sub.as_str()
                                    && !s.trim().is_empty()
                                {
                                    preview.blocks.push(ParsedSessionBlock::ToolResult {
                                        output: s.chars().take(1_500).collect(),
                                        is_error,
                                    });
                                }
                            }
                        }
                        "image" | "image_url" => extract_image_object(item, max_images, preview),
                        _ => {
                            if let Some(t) = item.get("text").and_then(|t| t.as_str())
                                && !t.trim().is_empty()
                            {
                                preview.blocks.push(ParsedSessionBlock::Turn {
                                    role: role.to_string(),
                                    markdown: t.trim().chars().take(4_000).collect(),
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        return;
    }

    if let Some(text) = val
        .get("text")
        .or_else(|| val.get("prompt"))
        .or_else(|| val.get("output"))
        .and_then(|v| v.as_str())
    {
        let cleaned = text.trim();
        if !cleaned.is_empty() {
            preview.blocks.push(ParsedSessionBlock::Turn {
                role: role.to_string(),
                markdown: cleaned.chars().take(4_000).collect(),
            });
        }
    }
}

fn push_image_block(
    media_type: String,
    bytes: Option<Vec<u8>>,
    size_bytes: usize,
    note: Option<String>,
    max_images: usize,
    preview: &mut ParsedSessionPreview,
) {
    preview.total_images_seen += 1;
    if let Some(raw) = bytes
        && preview.decoded_images < max_images
    {
        preview.decoded_images += 1;
        preview.blocks.push(ParsedSessionBlock::Image {
            media_type,
            bytes: raw,
            size_bytes,
        });
    } else {
        let why = note.unwrap_or_else(|| format!("preview cap ({max_images} images)"));
        preview.blocks.push(ParsedSessionBlock::ImagePlaceholder {
            media_type,
            size_bytes,
            note: why,
        });
    }
}

fn extract_image_object(
    item: &serde_json::Value,
    max_images: usize,
    preview: &mut ParsedSessionPreview,
) {
    use base64::Engine;

    if let Some(url) = item
        .pointer("/image_url/url")
        .or_else(|| item.get("url"))
        .and_then(|u| u.as_str())
        && let Some(img) = try_extract_data_uri_image(url)
    {
        push_image_block(
            img.media_type,
            img.bytes,
            img.size_bytes,
            img.note,
            max_images,
            preview,
        );
        return;
    }

    let Some(src) = item.get("source").and_then(|s| s.as_object()) else {
        return;
    };
    if src.get("type").and_then(|t| t.as_str()) != Some("base64") {
        return;
    }
    let media_type = src
        .get("media_type")
        .and_then(|m| m.as_str())
        .unwrap_or("image/png")
        .to_string();
    let Some(data_b64) = src.get("data").and_then(|d| d.as_str()) else {
        return;
    };
    let approx = (data_b64.len() * 3) / 4;
    if approx > MAX_DECODED_IMAGE_BYTES || preview.decoded_images >= max_images {
        push_image_block(
            media_type,
            None,
            approx,
            Some(if approx > MAX_DECODED_IMAGE_BYTES {
                "oversized for inline preview".to_string()
            } else {
                format!("preview cap ({max_images} images)")
            }),
            max_images,
            preview,
        );
        return;
    }
    let clean: String = data_b64.chars().filter(|c| !c.is_whitespace()).collect();
    match base64::engine::general_purpose::STANDARD.decode(&clean) {
        Ok(bytes) => {
            let sz = bytes.len();
            push_image_block(media_type, Some(bytes), sz, None, max_images, preview);
        }
        Err(_) => {
            push_image_block(
                media_type,
                None,
                approx,
                Some("invalid base64 payload".to_string()),
                max_images,
                preview,
            );
        }
    }
}

struct ExtractedDataUri {
    media_type: String,
    bytes: Option<Vec<u8>>,
    size_bytes: usize,
    note: Option<String>,
}

fn try_extract_data_uri_image(s: &str) -> Option<ExtractedDataUri> {
    use base64::Engine;
    let rest = s.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(";base64,")?;
    if !meta.starts_with("image/") {
        return None;
    }
    let approx = (payload.len() * 3) / 4;
    if approx > MAX_DECODED_IMAGE_BYTES {
        return Some(ExtractedDataUri {
            media_type: meta.to_string(),
            bytes: None,
            size_bytes: approx,
            note: Some("oversized for inline preview".to_string()),
        });
    }
    let clean: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    match base64::engine::general_purpose::STANDARD.decode(&clean) {
        Ok(bytes) => {
            let sz = bytes.len();
            Some(ExtractedDataUri {
                media_type: meta.to_string(),
                bytes: Some(bytes),
                size_bytes: sz,
                note: None,
            })
        }
        Err(_) => Some(ExtractedDataUri {
            media_type: meta.to_string(),
            bytes: None,
            size_bytes: approx,
            note: Some("invalid base64 payload".to_string()),
        }),
    }
}

/// Read a human-readable Markdown preview of the selected session (streaming, never dumps raw base64).
pub fn read_session_preview(session: &UnifiedSession, max_chars: usize) -> String {
    let parsed = read_session_parsed(session, 60, 0);
    let mut out = String::new();
    for block in parsed.blocks {
        match block {
            ParsedSessionBlock::Turn { role, markdown } => {
                out.push_str(&format!(
                    "### {}\n{}\n\n",
                    role.to_ascii_uppercase(),
                    markdown
                ));
            }
            ParsedSessionBlock::Thinking(t) => {
                out.push_str(&format!(
                    "> *Thinking ({} chars)*\n> {}\n\n",
                    t.len(),
                    t.lines().next().unwrap_or("")
                ));
            }
            ParsedSessionBlock::ToolCall { name, summary } => {
                out.push_str(&format!("- **Tool `{name}`**: `{summary}`\n\n"));
            }
            ParsedSessionBlock::ToolResult { output, is_error } => {
                let tag = if is_error { "error" } else { "result" };
                out.push_str(&format!("```{tag}\n{output}\n```\n\n"));
            }
            ParsedSessionBlock::Image {
                media_type,
                size_bytes,
                ..
            }
            | ParsedSessionBlock::ImagePlaceholder {
                media_type,
                size_bytes,
                ..
            } => {
                out.push_str(&format!(
                    "- *[Image: `{media_type}`, {}]*\n\n",
                    format_bytes(size_bytes as u64)
                ));
            }
            ParsedSessionBlock::Note(n) => {
                out.push_str(&format!("{n}\n\n"));
            }
        }
        if out.len() >= max_chars {
            out.truncate(max_chars);
            out.push_str("\n… [preview truncated]");
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveReport {
    pub zip_path: PathBuf,
    pub raw_bytes: u64,
    pub zip_bytes: u64,
    pub sessions_archived: usize,
    pub unique_images_extracted: usize,
    pub duplicate_images_deduped: usize,
    pub base64_bytes_saved: u64,
}

/// Zip one or more sessions into a portable `.zip` archive (ready for Google Drive upload).
/// Automatically extracts inline base64 image blocks inside `.jsonl` transcripts into
/// deduplicated binary files under `media/<hash>.<ext>`.
pub fn archive_sessions_to_zip(
    sessions: &[UnifiedSession],
    dest_zip: &Path,
) -> anyhow::Result<(PathBuf, u64)> {
    let report = archive_sessions_with_report(sessions, dest_zip, true)?;
    Ok((report.zip_path, report.zip_bytes))
}

/// Same as `archive_sessions_to_zip`, returning a full fidelity/dedup report.
pub fn archive_sessions_with_report(
    sessions: &[UnifiedSession],
    dest_zip: &Path,
    extract_base64_images: bool,
) -> anyhow::Result<ArchiveReport> {
    use std::collections::HashSet;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    if sessions.is_empty() {
        anyhow::bail!("No sessions selected to archive.");
    }
    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let file = std::fs::File::create(dest_zip)?;
    let mut zw = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut seen_media: HashSet<String> = HashSet::new();
    let mut stats = ArchiveReport {
        zip_path: dest_zip.to_path_buf(),
        raw_bytes: sessions.iter().map(|s| s.size_bytes).sum(),
        sessions_archived: sessions.len(),
        ..Default::default()
    };

    let manifest = serde_json::to_string_pretty(sessions)?;
    zw.start_file("manifest.json", opts)?;
    zw.write_all(manifest.as_bytes())?;

    for s in sessions {
        let prefix = format!("{}/{}", s.source.slug(), s.id);
        if s.path.is_file() {
            let fname = s
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("{}.jsonl", s.id));
            let is_jsonl = s.path.extension().and_then(|e| e.to_str()) == Some("jsonl");
            if extract_base64_images && is_jsonl {
                add_jsonl_extracting_media(
                    &mut zw,
                    &s.path,
                    &format!("{prefix}/{fname}"),
                    opts,
                    &mut seen_media,
                    &mut stats,
                )?;
            } else {
                zw.start_file(format!("{prefix}/{fname}"), opts)?;
                let mut f = std::fs::File::open(&s.path)?;
                std::io::copy(&mut f, &mut zw)?;
            }
            // Include SQLite WAL/SHM companions so archived DBs stay consistent.
            if is_sqlite_file(&s.path) {
                for companion in sqlite_companion_paths(&s.path) {
                    if let Some(cname) = companion.file_name() {
                        zw.start_file(format!("{prefix}/{}", cname.to_string_lossy()), opts)?;
                        let mut f = std::fs::File::open(&companion)?;
                        std::io::copy(&mut f, &mut zw)?;
                    }
                }
            }
            // Include sibling Claude Code subagents folder if present.
            let sibling_dir = s.path.with_extension("");
            if sibling_dir.is_dir() {
                add_dir_to_zip(
                    &mut zw,
                    &sibling_dir,
                    &format!("{prefix}/sub"),
                    opts,
                    extract_base64_images,
                    &mut seen_media,
                    &mut stats,
                )?;
            }
        } else if s.path.is_dir() {
            add_dir_to_zip(
                &mut zw,
                &s.path,
                &prefix,
                opts,
                extract_base64_images,
                &mut seen_media,
                &mut stats,
            )?;
        }
    }

    let report_json = serde_json::to_string_pretty(&stats)?;
    zw.start_file("archive_report.json", opts)?;
    zw.write_all(report_json.as_bytes())?;

    zw.finish()?;
    stats.zip_bytes = std::fs::metadata(dest_zip).map(|m| m.len()).unwrap_or(0);
    Ok(stats)
}

fn add_dir_to_zip(
    zw: &mut zip::ZipWriter<std::fs::File>,
    dir: &Path,
    archive_prefix: &str,
    opts: zip::write::SimpleFileOptions,
    extract_base64_images: bool,
    seen_media: &mut std::collections::HashSet<String>,
    stats: &mut ArchiveReport,
) -> anyhow::Result<()> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                let rel = p.strip_prefix(dir).unwrap_or(&p);
                let name = format!(
                    "{archive_prefix}/{}",
                    rel.display().to_string().replace('\\', "/")
                );
                let is_jsonl = p.extension().and_then(|e| e.to_str()) == Some("jsonl");
                if extract_base64_images && is_jsonl {
                    add_jsonl_extracting_media(zw, &p, &name, opts, seen_media, stats)?;
                } else {
                    zw.start_file(name, opts)?;
                    let mut f = std::fs::File::open(&p)?;
                    std::io::copy(&mut f, zw)?;
                }
            } else if p.is_dir() {
                stack.push(p);
            }
        }
    }
    Ok(())
}

fn add_jsonl_extracting_media(
    zw: &mut zip::ZipWriter<std::fs::File>,
    src_path: &Path,
    archive_name: &str,
    opts: zip::write::SimpleFileOptions,
    seen_media: &mut std::collections::HashSet<String>,
    stats: &mut ArchiveReport,
) -> anyhow::Result<()> {
    use std::io::{BufRead, BufReader, Write};

    let file = std::fs::File::open(src_path)?;
    let reader = BufReader::new(file);
    let mut pending_media: Vec<(String, Vec<u8>)> = Vec::new();
    let mut rewritten = String::new();

    for line_res in reader.lines() {
        let line = line_res?;
        if line.contains("base64")
            && let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&line)
        {
            extract_images_in_value(&mut val, seen_media, &mut pending_media, stats);
            rewritten.push_str(&serde_json::to_string(&val)?);
        } else {
            rewritten.push_str(&line);
        }
        rewritten.push('\n');
    }

    // Store rewritten JSONL first, then any newly extracted unique binary images (stored uncompressed
    // since PNG/JPEG/WebP are already compressed!).
    zw.start_file(archive_name, opts)?;
    zw.write_all(rewritten.as_bytes())?;

    let stored_opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (media_path, bytes) in pending_media {
        zw.start_file(media_path, stored_opts)?;
        zw.write_all(&bytes)?;
    }
    Ok(())
}

fn extract_images_in_value(
    val: &mut serde_json::Value,
    seen_media: &mut std::collections::HashSet<String>,
    pending_media: &mut Vec<(String, Vec<u8>)>,
    stats: &mut ArchiveReport,
) {
    use base64::Engine;

    match val {
        serde_json::Value::Object(map) => {
            // Anthropic / Claude Code format:
            // { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "..." } }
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
                let clean_b64: String = data_b64.chars().filter(|c| !c.is_whitespace()).collect();
                if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&clean_b64) {
                    let ext = media_ext(&media_type);
                    let hash = fnv1a_hex(&decoded);
                    let media_path = format!("media/{hash}.{ext}");
                    stats.base64_bytes_saved = stats
                        .base64_bytes_saved
                        .saturating_add(data_b64.len().saturating_sub(decoded.len()) as u64);
                    if seen_media.insert(media_path.clone()) {
                        stats.unique_images_extracted += 1;
                        pending_media.push((media_path.clone(), decoded));
                    } else {
                        stats.duplicate_images_deduped += 1;
                        stats.base64_bytes_saved = stats
                            .base64_bytes_saved
                            .saturating_add(decoded.len() as u64);
                    }
                    map.insert("type".into(), serde_json::json!("image_ref"));
                    map.insert(
                        "source".into(),
                        serde_json::json!({
                            "type": "archive_file",
                            "media_type": media_type,
                            "archive_path": media_path,
                            "hash": hash,
                        }),
                    );
                    return;
                }
            }
            for v in map.values_mut() {
                extract_images_in_value(v, seen_media, pending_media, stats);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr.iter_mut() {
                extract_images_in_value(v, seen_media, pending_media, stats);
            }
        }
        _ => {}
    }
}

fn media_ext(media_type: &str) -> &'static str {
    match media_type.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        _ => "png",
    }
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}-{:x}", bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn extracts_and_deduplicates_base64_images_in_archive() {
        use base64::Engine;
        let tmp = std::env::temp_dir().join(format!("kraut-b64-arch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fake_png = vec![0x89u8, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];
        let b64 = base64::engine::general_purpose::STANDARD.encode(&fake_png);
        let line = format!(
            "{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"source\":{{\"type\":\"base64\",\"media_type\":\"image/png\",\"data\":\"{b64}\"}}}}]}}\n"
        );
        let src = tmp.join("img-sess.jsonl");
        // Write the exact same image twice to verify deduplication.
        std::fs::write(&src, format!("{line}{line}")).unwrap();
        let session = UnifiedSession {
            id: "img-sess".into(),
            source: SessionSource::ClaudeCode,
            title: "images".into(),
            project_hint: "demo".into(),
            path: src,
            size_bytes: (line.len() * 2) as u64,
            file_count: 1,
            modified: Utc::now(),
            is_dir: false,
        };
        let dest = tmp.join("with-media.zip");
        let rep = archive_sessions_with_report(&[session], &dest, true).unwrap();
        assert_eq!(rep.unique_images_extracted, 1);
        assert_eq!(rep.duplicate_images_deduped, 1);
        assert!(rep.base64_bytes_saved > 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn archives_session_to_zip_with_manifest() {
        let tmp = std::env::temp_dir().join(format!("kraut-arch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let src = tmp.join("sess-1.jsonl");
        std::fs::write(&src, "{\"role\":\"user\",\"content\":\"hello world\"}\n").unwrap();
        let session = UnifiedSession {
            id: "sess-1".into(),
            source: SessionSource::ClaudeCode,
            title: "hello world".into(),
            project_hint: "demo".into(),
            path: src,
            size_bytes: 40,
            file_count: 1,
            modified: Utc::now(),
            is_dir: false,
        };
        let dest = tmp.join("backup.zip");
        let (p, sz) = archive_sessions_to_zip(&[session], &dest).unwrap();
        assert!(p.is_file());
        assert!(sz > 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scans_opencode_sqlite_worktree_snapshot_and_legacy_layout() {
        let tmp =
            std::env::temp_dir().join(format!("kraut-opencode-scan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(tmp.join("storage/session")).unwrap();
        std::fs::create_dir_all(tmp.join("worktree/9fe76a")).unwrap();
        std::fs::create_dir_all(tmp.join("snapshot/2c1832c47d02")).unwrap();
        std::fs::create_dir_all(tmp.join("shell/f7c9ae6a28a4")).unwrap();
        std::fs::create_dir_all(tmp.join("log")).unwrap();

        std::fs::write(tmp.join("opencode.db"), vec![1u8; 64]).unwrap();
        std::fs::write(tmp.join("opencode.db-wal"), vec![2u8; 16]).unwrap();
        std::fs::write(tmp.join("opencode.db-shm"), vec![3u8; 8]).unwrap();
        std::fs::write(tmp.join("storage/session/legacy-1.json"), "{}").unwrap();
        std::fs::write(tmp.join("worktree/9fe76a/file.txt"), "worktree-data").unwrap();
        std::fs::write(tmp.join("snapshot/2c1832c47d02/snap.bin"), "snap").unwrap();
        std::fs::write(tmp.join("shell/f7c9ae6a28a4/out.log"), "cmd-output").unwrap();
        std::fs::write(tmp.join("log/opencode.log"), "log-entry").unwrap();

        let mut out = Vec::new();
        scan_opencode(&tmp, &mut out);

        let db = out.iter().find(|s| s.id == "opencode-db").unwrap();
        assert_eq!(db.source, SessionSource::OpenCode);
        assert_eq!(db.size_bytes, 64 + 16 + 8);
        assert_eq!(db.file_count, 3);
        assert!(read_session_preview(db, 500).contains("opencode.db-wal"));

        assert!(out.iter().any(|s| s.id == "legacy-1"));
        assert!(out.iter().any(|s| s.id == "worktree-9fe76a"));
        assert!(out.iter().any(|s| s.id == "snapshot-2c1832c47d02"));
        assert!(out.iter().any(|s| s.id == "shell-f7c9ae6a28a4"));
        assert!(out.iter().any(|s| s.id == "opencode-logs"));

        // Verify archiving the SQLite entry bundles WAL/SHM companions into the zip.
        let dest = tmp.join("opencode-db.zip");
        archive_sessions_to_zip(std::slice::from_ref(db), &dest).unwrap();
        let file = std::fs::File::open(&dest).unwrap();
        let za = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = za.file_names().map(|r| r.unwrap().into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with("/opencode.db")));
        assert!(names.iter().any(|n| n.ends_with("/opencode.db-wal")));
        assert!(names.iter().any(|n| n.ends_with("/opencode.db-shm")));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scans_kimi_cli_and_desktop_excluding_auth_stores() {
        let tmp = std::env::temp_dir().join(format!("kraut-kimi-scan-{}", uuid::Uuid::new_v4()));
        let cli_root = tmp.join("cli");
        let desk_root = tmp.join("kimi-desktop");
        std::fs::create_dir_all(&cli_root).unwrap();
        std::fs::create_dir_all(desk_root.join("kimi-agent")).unwrap();
        std::fs::create_dir_all(desk_root.join("file-history/v1")).unwrap();
        std::fs::create_dir_all(desk_root.join("daimon-share/daimon/logs")).unwrap();
        std::fs::create_dir_all(desk_root.join("bridge-store")).unwrap();

        std::fs::write(
            cli_root.join("kimi-1.jsonl"),
            "{\"role\":\"user\",\"content\":\"hello from kimi\"}\n",
        )
        .unwrap();
        std::fs::write(desk_root.join("kimi-agent/overload-recovery.sqlite"), "db").unwrap();
        std::fs::write(desk_root.join("file-history/v1/catalog.sqlite"), "cat").unwrap();
        std::fs::write(
            desk_root.join("daimon-share/daimon/logs/events.jsonl"),
            "{}",
        )
        .unwrap();
        std::fs::write(desk_root.join("bridge-store/token-store.json"), "secret").unwrap();

        let mut out = Vec::new();
        scan_kimi_cli(&cli_root, &mut out);
        scan_kimi_desktop(&desk_root, &mut out);

        let cli = out.iter().find(|s| s.id == "kimi-1").unwrap();
        assert_eq!(cli.source, SessionSource::Kimi);
        assert_eq!(cli.title, "hello from kimi");
        assert!(out.iter().any(|s| s.id == "kimi-desktop-agent"));
        assert!(out.iter().any(|s| s.id == "kimi-desktop-history"));
        assert!(out.iter().any(|s| s.id == "kimi-desktop-logs"));
        assert!(!out.iter().any(|s| s.project_hint.contains("bridge-store")));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
