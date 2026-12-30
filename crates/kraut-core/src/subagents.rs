use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAgentDef {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

/// Loads custom agent definitions from `--agents <json-or-file>`.
///
/// Expected JSON shape:
/// ```json
/// {
///   "reviewer": {
///     "description": "Code reviewer",
///     "prompt": "Review carefully.",
///     "tools": ["Read", "Grep"],
///     "model": "sonnet"
///   }
/// }
/// ```
pub fn load_custom_agents(spec: Option<&str>) -> Result<BTreeMap<String, CustomAgentDef>> {
    let Some(raw_spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(BTreeMap::new());
    };

    let json_text = if raw_spec.starts_with('{') {
        raw_spec.to_string()
    } else {
        std::fs::read_to_string(raw_spec)
            .with_context(|| format!("failed to read custom agents file '{raw_spec}'"))?
    };

    let mut agents: BTreeMap<String, CustomAgentDef> =
        serde_json::from_str(&json_text).context("failed to parse custom agents JSON")?;

    for (key, def) in &mut agents {
        if def.name.trim().is_empty() {
            def.name = key.clone();
        }
    }

    Ok(agents)
}

/// Resolves the active custom agent, preferring the CLI `--agent` name over
/// the settings default agent name.
pub fn resolve_active_agent<'a>(
    agents: &'a BTreeMap<String, CustomAgentDef>,
    name: Option<&str>,
    settings_agent: Option<&str>,
) -> Option<&'a CustomAgentDef> {
    let target = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| settings_agent.map(str::trim).filter(|s| !s.is_empty()))?;

    agents.get(target).or_else(|| {
        agents
            .values()
            .find(|a| a.name.eq_ignore_ascii_case(target))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn loads_inline_json_and_resolves_priority() {
        let json = r#"{
            "reviewer": {
                "description": "Reviews PRs",
                "prompt": "Find bugs.",
                "tools": ["Read", "Grep"],
                "model": "sonnet",
                "effort": "high"
            },
            "writer": {
                "description": "Writes docs",
                "prompt": "Be concise."
            }
        }"#;

        let agents = load_custom_agents(Some(json)).expect("should parse inline JSON");
        assert_eq!(agents.len(), 2);
        assert_eq!(agents["reviewer"].name, "reviewer");
        assert_eq!(
            agents["reviewer"].tools.as_deref(),
            Some(&["Read".to_string(), "Grep".to_string()][..])
        );
        assert_eq!(agents["reviewer"].model.as_deref(), Some("sonnet"));
        assert_eq!(agents["reviewer"].effort.as_deref(), Some("high"));

        assert_eq!(
            resolve_active_agent(&agents, Some("writer"), Some("reviewer"))
                .map(|a| a.name.as_str()),
            Some("writer")
        );
        assert_eq!(
            resolve_active_agent(&agents, None, Some("reviewer")).map(|a| a.name.as_str()),
            Some("reviewer")
        );
        assert_eq!(resolve_active_agent(&agents, Some("missing"), None), None);
        assert_eq!(resolve_active_agent(&agents, None, None), None);
    }

    #[test]
    fn loads_from_file_and_handles_empty_spec() {
        assert!(load_custom_agents(None).unwrap().is_empty());
        assert!(load_custom_agents(Some("   ")).unwrap().is_empty());

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "kraut-core-agents-{}-{nanos}.json",
            std::process::id()
        ));
        std::fs::write(
            &path,
            r#"{"auditor":{"name":"Security Auditor","description":"Audits code","prompt":"Check OWASP"}}"#,
        )
        .unwrap();

        let agents = load_custom_agents(Some(path.to_str().unwrap())).expect("should read file");
        assert_eq!(agents["auditor"].name, "Security Auditor");
        assert_eq!(
            resolve_active_agent(&agents, Some("security auditor"), None).map(|a| a.name.as_str()),
            Some("Security Auditor")
        );

        let _ = std::fs::remove_file(&path);
    }
}
