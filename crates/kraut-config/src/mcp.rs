use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfig {
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, McpServerConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum McpServerConfig {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        #[serde(rename = "type")]
        transport: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

impl McpConfig {
    /// Load MCP server definitions from `~/.claude.json`, OMP/Pi configs
    /// (`~/.omp/agent/mcp.json`, `<cwd>/.omp/mcp.json`, `<cwd>/.omp/agent/mcp.json`),
    /// `<cwd>/.mcp.json`, `<cwd>/.claude/mcp.json`, and any `--mcp-config` strings/paths.
    pub fn load(cwd: &Path, strict: bool, extra_specs: &[String]) -> Self {
        let mut out = McpConfig::default();

        if !strict {
            if let Some(home) = dirs::home_dir() {
                // Lower-precedence external agent stores first so Kraut/Claude project configs win.
                merge_mcp_file(&mut out, &home.join(".omp").join("agent").join("mcp.json"));
                merge_mcp_file(&mut out, &home.join(".pi").join("agent").join("mcp.json"));
                merge_mcp_file(&mut out, &home.join(".claude.json"));
            }
            merge_mcp_file(&mut out, &cwd.join(".omp").join("mcp.json"));
            merge_mcp_file(&mut out, &cwd.join(".omp").join("agent").join("mcp.json"));
            merge_mcp_file(&mut out, &cwd.join(".mcp.json"));
            merge_mcp_file(&mut out, &cwd.join(".claude").join("mcp.json"));
        }

        for spec in extra_specs {
            let trimmed = spec.trim();
            if trimmed.starts_with('{') {
                if let Ok(cfg) = serde_json::from_str::<McpConfig>(trimmed) {
                    out.mcp_servers.extend(cfg.mcp_servers);
                }
            } else {
                merge_mcp_file(&mut out, &PathBuf::from(trimmed));
            }
        }
        out
    }
}

fn merge_mcp_file(target: &mut McpConfig, path: &Path) {
    if !path.is_file() {
        return;
    }
    if let Ok(text) = std::fs::read_to_string(path)
        && let Ok(cfg) = serde_json::from_str::<McpConfig>(&text)
    {
        target.mcp_servers.extend(cfg.mcp_servers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_omp_and_claude_project_mcp_with_precedence() {
        let tmp = std::env::temp_dir().join(format!(
            "kraut-mcp-omp-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(tmp.join(".omp").join("agent")).unwrap();
        std::fs::create_dir_all(tmp.join(".claude")).unwrap();
        std::fs::write(
            tmp.join(".omp").join("mcp.json"),
            r#"{"mcpServers":{"omp-only":{"command":"omp-srv"},"shared":{"command":"from-omp"}}}"#,
        )
        .unwrap();
        std::fs::write(
            tmp.join(".omp").join("agent").join("mcp.json"),
            r#"{"mcpServers":{"omp-agent":{"command":"omp-agent-srv"}}}"#,
        )
        .unwrap();
        std::fs::write(
            tmp.join(".claude").join("mcp.json"),
            r#"{"mcpServers":{"shared":{"command":"from-claude"}}}"#,
        )
        .unwrap();

        let cfg = McpConfig::load(&tmp, false, &[]);
        assert!(cfg.mcp_servers.contains_key("omp-only"));
        assert!(cfg.mcp_servers.contains_key("omp-agent"));
        match cfg.mcp_servers.get("shared") {
            Some(McpServerConfig::Stdio { command, .. }) => assert_eq!(command, "from-claude"),
            other => panic!("unexpected shared entry: {other:?}"),
        }

        let strict_cfg = McpConfig::load(&tmp, true, &[]);
        assert!(strict_cfg.mcp_servers.is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
