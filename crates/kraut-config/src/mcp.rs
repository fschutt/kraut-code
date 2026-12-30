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
    /// Load MCP server definitions from `~/.claude.json`, `<cwd>/.mcp.json`,
    /// and any `--mcp-config` strings/paths.
    pub fn load(cwd: &Path, strict: bool, extra_specs: &[String]) -> Self {
        let mut out = McpConfig::default();

        if !strict {
            if let Some(home) = dirs::home_dir() {
                let global = home.join(".claude.json");
                merge_mcp_file(&mut out, &global);
            }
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
