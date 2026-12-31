use kraut_config::{HooksConfig, McpConfig};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct PluginMarkdownItem {
    pub name: String,
    pub path: PathBuf,
    pub description: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    pub name: String,
    pub root: PathBuf,
    pub version: Option<String>,
    pub description: Option<String>,
    pub commands: Vec<PluginMarkdownItem>,
    pub skills: Vec<PluginMarkdownItem>,
    pub mcp_config: McpConfig,
    pub hooks: HooksConfig,
}

/// Loads local plugins from `--plugin-dir` paths.
///
/// For each directory:
/// - If it contains `.claude-plugin/plugin.json` or `plugin.json`, loads that plugin.
/// - Otherwise, treats it as a container folder and loads each child directory
///   that contains a plugin manifest.
/// - `.zip` paths are skipped gracefully with a warning.
pub fn load_plugins(dirs: &[PathBuf], skip_mcp: bool) -> (Vec<LoadedPlugin>, Vec<String>) {
    let mut plugins = Vec::new();
    let mut warnings = Vec::new();

    for dir in dirs {
        if dir
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            match extract_plugin_zip(dir) {
                Ok(extracted_dir) => {
                    if let Some(manifest) = find_manifest(&extracted_dir) {
                        if let Some(plugin) =
                            load_single_plugin(&extracted_dir, &manifest, skip_mcp, &mut warnings)
                        {
                            plugins.push(plugin);
                        }
                    } else {
                        let before = plugins.len();
                        if let Ok(rd) = std::fs::read_dir(&extracted_dir) {
                            let mut children: Vec<PathBuf> = rd
                                .filter_map(Result::ok)
                                .map(|e| e.path())
                                .filter(|p| p.is_dir())
                                .collect();
                            children.sort();
                            for child in children {
                                if let Some(manifest) = find_manifest(&child)
                                    && let Some(plugin) = load_single_plugin(
                                        &child,
                                        &manifest,
                                        skip_mcp,
                                        &mut warnings,
                                    )
                                {
                                    plugins.push(plugin);
                                }
                            }
                        }
                        if plugins.len() == before {
                            warnings.push(format!(
                                "no plugin manifests found inside zip archive {}",
                                dir.display()
                            ));
                        }
                    }
                }
                Err(e) => {
                    warnings.push(format!(
                        "failed to extract plugin archive {}: {e}",
                        dir.display()
                    ));
                }
            }
            continue;
        }

        if !dir.exists() {
            warnings.push(format!("plugin directory not found: {}", dir.display()));
            continue;
        }
        if !dir.is_dir() {
            warnings.push(format!("plugin path is not a directory: {}", dir.display()));
            continue;
        }

        if let Some(manifest) = find_manifest(dir) {
            if let Some(plugin) = load_single_plugin(dir, &manifest, skip_mcp, &mut warnings) {
                plugins.push(plugin);
            }
            continue;
        }

        // Container directory of multiple plugins.
        let mut children = match std::fs::read_dir(dir) {
            Ok(rd) => rd
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect::<Vec<_>>(),
            Err(e) => {
                warnings.push(format!(
                    "failed to read plugin directory {}: {e}",
                    dir.display()
                ));
                continue;
            }
        };
        children.sort();

        let before = plugins.len();
        for child in children {
            if let Some(manifest) = find_manifest(&child)
                && let Some(plugin) = load_single_plugin(&child, &manifest, skip_mcp, &mut warnings)
            {
                plugins.push(plugin);
            }
        }

        if plugins.len() == before {
            warnings.push(format!("no plugin manifests found under {}", dir.display()));
        }
    }

    (plugins, warnings)
}

/// Extract a plugin `.zip` archive safely into `~/.kraut/plugins-cache/<stem>/`
/// (rejecting path-traversal entries via `enclosed_name()`).
pub fn extract_plugin_zip(zip_path: &Path) -> Result<PathBuf, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let stem = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("plugin");
    let safe_stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cache_root = dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("plugins-cache")
        .join(format!("{safe_stem}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_root);
    std::fs::create_dir_all(&cache_root).map_err(|e| e.to_string())?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!(
                "unsafe zip entry path rejected: {}",
                entry.name().unwrap_or_default()
            ));
        };
        let out_path = cache_root.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out_file = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out_file).map_err(|e| e.to_string())?;
        }
    }
    Ok(cache_root)
}

/// Download remote plugin `.zip` URLs for `--plugin-url` into `~/.kraut/plugins-cache/`.
pub async fn fetch_plugin_urls(urls: &[String]) -> (Vec<PathBuf>, Vec<String>) {
    let mut paths = Vec::new();
    let mut warnings = Vec::new();
    if urls.is_empty() {
        return (paths, warnings);
    }
    let dl_dir = dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".kraut")
        .join("plugins-cache")
        .join("downloads");
    if let Err(e) = std::fs::create_dir_all(&dl_dir) {
        warnings.push(format!("failed to create plugin download dir: {e}"));
        return (paths, warnings);
    }
    crate::ensure_tls_provider();
    let client = reqwest::Client::new();
    for (idx, url) in urls.iter().enumerate() {
        let resp = match client.get(url).send().await {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                warnings.push(format!("plugin URL {url} returned HTTP {}", r.status()));
                continue;
            }
            Err(e) => {
                warnings.push(format!("failed to fetch plugin URL {url}: {e}"));
                continue;
            }
        };
        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                warnings.push(format!("failed to read plugin URL {url}: {e}"));
                continue;
            }
        };
        let file_name = url
            .rsplit('/')
            .next()
            .and_then(|s| s.split('?').next())
            .filter(|s| s.ends_with(".zip"))
            .map(str::to_string)
            .unwrap_or_else(|| format!("plugin-{idx}.zip"));
        let dest = dl_dir.join(file_name);
        if let Err(e) = std::fs::write(&dest, &bytes) {
            warnings.push(format!(
                "failed to save plugin archive {}: {e}",
                dest.display()
            ));
            continue;
        }
        paths.push(dest);
    }
    (paths, warnings)
}

fn find_manifest(dir: &Path) -> Option<PathBuf> {
    let claude_manifest = dir.join(".claude-plugin").join("plugin.json");
    if claude_manifest.is_file() {
        return Some(claude_manifest);
    }
    let root_manifest = dir.join("plugin.json");
    if root_manifest.is_file() {
        return Some(root_manifest);
    }
    None
}

fn load_single_plugin(
    root: &Path,
    manifest_path: &Path,
    skip_mcp: bool,
    warnings: &mut Vec<String>,
) -> Option<LoadedPlugin> {
    let raw = match std::fs::read_to_string(manifest_path) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!(
                "failed to read plugin manifest {}: {e}",
                manifest_path.display()
            ));
            return None;
        }
    };
    let manifest: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!(
                "failed to parse plugin manifest {}: {e}",
                manifest_path.display()
            ));
            return None;
        }
    };

    let fallback_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("plugin")
        .to_string();
    let name = manifest
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or(fallback_name);
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let description = manifest
        .get("description")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);

    let commands = load_commands(&root.join("commands"), warnings);
    let skills = load_skills(&root.join("skills"), warnings);

    let mcp_config = if skip_mcp {
        McpConfig::default()
    } else {
        load_mcp_config(&root.join(".mcp.json"), warnings)
    };

    let hooks = load_hooks_config(&root.join("hooks").join("hooks.json"), warnings);

    Some(LoadedPlugin {
        name,
        root: root.to_path_buf(),
        version,
        description,
        commands,
        skills,
        mcp_config,
        hooks,
    })
}

fn load_commands(commands_dir: &Path, warnings: &mut Vec<String>) -> Vec<PluginMarkdownItem> {
    if !commands_dir.is_dir() {
        return Vec::new();
    }
    let mut paths = match std::fs::read_dir(commands_dir) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            })
            .collect::<Vec<_>>(),
        Err(e) => {
            warnings.push(format!(
                "failed to read plugin commands dir {}: {e}",
                commands_dir.display()
            ));
            return Vec::new();
        }
    };
    paths.sort();

    let mut items = Vec::new();
    for path in paths {
        let fallback_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("command")
            .to_string();
        if let Some(item) = read_markdown_item(&path, &fallback_name, warnings) {
            items.push(item);
        }
    }
    items
}

/// Auto-discover external `SKILL.md` files from OMP and Pi directories:
/// - `~/.omp/skills/`, `~/.omp/plugins/*/skills/`, `~/.pi/skills/`
/// - `<cwd>/.omp/skills/`, `<cwd>/.pi/skills/`
///
/// Deduplicates by skill name (project-local entries take precedence).
pub fn discover_external_skills(cwd: &Path) -> Vec<PluginMarkdownItem> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".omp").join("skills"));
        let omp_plugins = home.join(".omp").join("plugins");
        if let Ok(rd) = std::fs::read_dir(&omp_plugins) {
            let mut dirs: Vec<PathBuf> = rd
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort();
            for p in dirs {
                roots.push(p.join("skills"));
                roots.push(p);
            }
        }
        roots.push(home.join(".pi").join("skills"));
    }
    roots.push(cwd.join(".omp").join("skills"));
    roots.push(cwd.join(".pi").join("skills"));

    discover_skills_in_roots(&roots)
}

fn discover_skills_in_roots(roots: &[PathBuf]) -> Vec<PluginMarkdownItem> {
    let mut by_name: std::collections::BTreeMap<String, PluginMarkdownItem> =
        std::collections::BTreeMap::new();
    let mut warnings = Vec::new();
    for root in roots {
        for item in load_skills(root, &mut warnings) {
            by_name.insert(item.name.clone(), item);
        }
        // Also support a direct SKILL.md placed right inside a plugin folder.
        let direct = root.join("SKILL.md");
        if direct.is_file() {
            let fallback = root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("skill")
                .to_string();
            if let Some(item) = read_markdown_item(&direct, &fallback, &mut warnings) {
                by_name.insert(item.name.clone(), item);
            }
        }
    }
    by_name.into_values().collect()
}

fn load_skills(skills_dir: &Path, warnings: &mut Vec<String>) -> Vec<PluginMarkdownItem> {
    if !skills_dir.is_dir() {
        return Vec::new();
    }
    let mut dirs = match std::fs::read_dir(skills_dir) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect::<Vec<_>>(),
        Err(e) => {
            warnings.push(format!(
                "failed to read plugin skills dir {}: {e}",
                skills_dir.display()
            ));
            return Vec::new();
        }
    };
    dirs.sort();

    let mut items = Vec::new();
    for dir in dirs {
        let skill_md = dir.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let fallback_name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("skill")
            .to_string();
        if let Some(item) = read_markdown_item(&skill_md, &fallback_name, warnings) {
            items.push(item);
        }
    }
    items
}

fn read_markdown_item(
    path: &Path,
    fallback_name: &str,
    warnings: &mut Vec<String>,
) -> Option<PluginMarkdownItem> {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!("failed to read {}: {e}", path.display()));
            return None;
        }
    };
    let (fm_name, fm_desc, body) = parse_frontmatter(&raw);
    Some(PluginMarkdownItem {
        name: fm_name.unwrap_or_else(|| fallback_name.to_string()),
        path: path.to_path_buf(),
        description: fm_desc.unwrap_or_default(),
        body: body.to_string(),
    })
}

fn parse_frontmatter(raw: &str) -> (Option<String>, Option<String>, &str) {
    let rest = if let Some(after) = raw.strip_prefix("---\r\n") {
        after
    } else if let Some(after) = raw.strip_prefix("---\n") {
        after
    } else {
        return (None, None, raw);
    };

    let mut name = None;
    let mut description = None;
    let mut offset = 0usize;

    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        offset += line.len();
        if trimmed == "---" {
            let body = rest[offset..].trim_start_matches(['\r', '\n']);
            return (name, description, body);
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = strip_yaml_quotes(v.trim());
            match key {
                "name" if !val.is_empty() => name = Some(val.to_string()),
                "description" if !val.is_empty() => description = Some(val.to_string()),
                _ => {}
            }
        }
    }

    (None, None, raw)
}

fn strip_yaml_quotes(s: &str) -> &str {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn load_mcp_config(path: &Path, warnings: &mut Vec<String>) -> McpConfig {
    if !path.is_file() {
        return McpConfig::default();
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!("failed to read {}: {e}", path.display()));
            return McpConfig::default();
        }
    };
    match serde_json::from_str::<McpConfig>(&raw) {
        Ok(cfg) => cfg,
        Err(e) => {
            warnings.push(format!("failed to parse {}: {e}", path.display()));
            McpConfig::default()
        }
    }
}

fn load_hooks_config(path: &Path, warnings: &mut Vec<String>) -> HooksConfig {
    if !path.is_file() {
        return HooksConfig::default();
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!("failed to read {}: {e}", path.display()));
            return HooksConfig::default();
        }
    };
    let value: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            warnings.push(format!("failed to parse {}: {e}", path.display()));
            return HooksConfig::default();
        }
    };
    // Claude Code plugin hooks.json may wrap events under a top-level "hooks" object.
    let target = value
        .get("hooks")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or(value);
    match serde_json::from_value::<HooksConfig>(target) {
        Ok(cfg) => cfg,
        Err(e) => {
            warnings.push(format!("failed to decode hooks in {}: {e}", path.display()));
            HooksConfig::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "kraut-core-plugins-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn loads_single_plugin_and_respects_skip_mcp() {
        let root = make_temp_dir("single");
        write_file(
            &root.join(".claude-plugin/plugin.json"),
            r#"{"name":"demo-plugin","version":"1.2.3","description":"Demo plugin"}"#,
        );
        write_file(
            &root.join("commands/deploy.md"),
            "---\ndescription: Deploy the app\n---\nRun deploy steps.",
        );
        write_file(
            &root.join("skills/lint/SKILL.md"),
            "---\nname: smart-lint\ndescription: \"Run smart linter\"\n---\nCheck code carefully.",
        );
        write_file(
            &root.join(".mcp.json"),
            r#"{"mcpServers":{"demo":{"command":"echo","args":["hi"]}}}"#,
        );
        write_file(
            &root.join("hooks/hooks.json"),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"true"}]}]}}"#,
        );

        let (plugins, warnings) = load_plugins(std::slice::from_ref(&root), false);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(plugins.len(), 1);
        let p = &plugins[0];
        assert_eq!(p.name, "demo-plugin");
        assert_eq!(p.version.as_deref(), Some("1.2.3"));
        assert_eq!(p.description.as_deref(), Some("Demo plugin"));
        assert_eq!(p.commands.len(), 1);
        assert_eq!(p.commands[0].name, "deploy");
        assert_eq!(p.commands[0].description, "Deploy the app");
        assert_eq!(p.commands[0].body, "Run deploy steps.");
        assert_eq!(p.skills.len(), 1);
        assert_eq!(p.skills[0].name, "smart-lint");
        assert_eq!(p.skills[0].description, "Run smart linter");
        assert_eq!(p.skills[0].body, "Check code carefully.");
        assert!(p.mcp_config.mcp_servers.contains_key("demo"));
        assert!(p.hooks.contains_key("PreToolUse"));

        let (no_mcp_plugins, warnings2) = load_plugins(std::slice::from_ref(&root), true);
        assert!(warnings2.is_empty());
        assert_eq!(no_mcp_plugins.len(), 1);
        assert!(no_mcp_plugins[0].mcp_config.mcp_servers.is_empty());
        assert!(no_mcp_plugins[0].hooks.contains_key("PreToolUse"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn loads_child_plugins_from_container_dir_and_warns_on_zip() {
        let root = make_temp_dir("container");
        write_file(&root.join("alpha/plugin.json"), r#"{"name":"alpha"}"#);
        write_file(
            &root.join("beta/.claude-plugin/plugin.json"),
            r#"{"name":"beta"}"#,
        );
        std::fs::create_dir_all(root.join("not-a-plugin")).unwrap();

        let fake_zip = root.join("archive.zip");
        let (plugins, warnings) = load_plugins(&[root.clone(), fake_zip], false);
        assert_eq!(
            plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("failed to extract"));

        // Build a real .zip archive and verify extraction + loading works.
        let real_zip = root.join("zipped-plugin.zip");
        {
            use std::io::Write;
            let f = std::fs::File::create(&real_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("plugin.json", opts).unwrap();
            zw.write_all(br#"{"name":"zipped-demo","version":"0.1.0"}"#)
                .unwrap();
            zw.finish().unwrap();
        }
        let (zp, zw) = load_plugins(&[real_zip], false);
        assert!(zw.is_empty(), "unexpected zip warnings: {zw:?}");
        assert_eq!(zp.len(), 1);
        assert_eq!(zp[0].name, "zipped-demo");
        let _ = std::fs::remove_dir_all(&zp[0].root);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discovers_external_omp_and_pi_skills_with_project_override() {
        let root = make_temp_dir("external-skills");
        let global_dir = root.join("global-omp-skills");
        let proj_dir = root.join("project-omp-skills");

        write_file(
            &global_dir.join("review/SKILL.md"),
            "---\nname: omp-review\ndescription: Global review\n---\nGlobal body.",
        );
        write_file(
            &global_dir.join("deploy/SKILL.md"),
            "---\nname: omp-deploy\ndescription: Global deploy\n---\nDeploy body.",
        );
        write_file(
            &proj_dir.join("review/SKILL.md"),
            "---\nname: omp-review\ndescription: Project review\n---\nProject body.",
        );

        let skills = discover_skills_in_roots(&[global_dir, proj_dir]);
        assert_eq!(skills.len(), 2);
        let review = skills.iter().find(|s| s.name == "omp-review").unwrap();
        assert_eq!(review.description, "Project review");
        assert_eq!(review.body, "Project body.");
        assert!(skills.iter().any(|s| s.name == "omp-deploy"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
