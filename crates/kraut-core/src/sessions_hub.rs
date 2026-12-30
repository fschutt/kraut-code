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
}

impl SessionSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude / Kraut",
            Self::Antigravity => "Antigravity",
            Self::GeminiCli => "Gemini CLI",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Antigravity => "antigravity",
            Self::GeminiCli => "gemini",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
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

/// Compute recursive size and file count for a file or directory.
pub fn path_disk_usage(path: &Path) -> (u64, usize) {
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
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                total = total.saturating_add(std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0));
                count += 1;
            } else if p.is_dir() {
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

    // Largest or newest first? Newest first in sidebar feels natural; disk overview sorts by size.
    out.sort_by_key(|a| std::cmp::Reverse(a.modified));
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
        if !proj_path.is_dir() {
            continue;
        }
        let proj_name = proj.file_name().to_string_lossy().to_string();
        let Ok(entries) = std::fs::read_dir(&proj_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("jsonl") {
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
        if id.starts_with('.') {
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
        if !p.is_dir() {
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

fn scan_opencode(root: &Path, out: &mut Vec<UnifiedSession>) {
    let storage = root.join("storage").join("session");
    if !storage.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&storage) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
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

/// Read a human-readable preview of the selected session (first ~120 lines/messages).
pub fn read_session_preview(session: &UnifiedSession, max_chars: usize) -> String {
    let target = if session.is_dir {
        let ant = session.path.join(".system_generated/logs/transcript.jsonl");
        if ant.is_file() {
            ant
        } else {
            return format!(
                "{} session ({})\nPath: {}\nSize: {} ({} file(s))\nModified: {}",
                session.source.label(),
                session.id,
                session.path.display(),
                format_bytes(session.size_bytes),
                session.file_count,
                session.modified.format("%Y-%m-%d %H:%M UTC")
            );
        }
    } else {
        session.path.clone()
    };

    let Ok(text) = std::fs::read_to_string(&target) else {
        return format!("Unable to read {}", target.display());
    };
    let mut out = String::new();
    for line in text.lines().take(60) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(line) {
            let role = val
                .pointer("/message/role")
                .or_else(|| val.get("role"))
                .and_then(|r| r.as_str())
                .unwrap_or("entry");
            let body = val
                .pointer("/message/content")
                .and_then(|c| {
                    c.as_str().map(str::to_string).or_else(|| {
                        c.as_array().map(|arr| {
                            arr.iter()
                                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                    })
                })
                .or_else(|| {
                    val.get("content")
                        .and_then(|c| c.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_default();
            if !body.trim().is_empty() {
                out.push_str(&format!("[{role}] {}\n\n", body.trim()));
                if out.len() >= max_chars {
                    out.truncate(max_chars);
                    out.push_str("\n… [preview truncated]");
                    break;
                }
            }
        }
    }
    if out.is_empty() {
        format!(
            "{} session ({})\nSize: {} ({} file(s))",
            session.source.label(),
            session.id,
            format_bytes(session.size_bytes),
            session.file_count
        )
    } else {
        out
    }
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
}
