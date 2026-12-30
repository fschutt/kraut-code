use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use futures::future::join_all;
use reqwest::header::{HeaderName, HeaderValue};
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock, ResourceContents, Tool};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use rmcp::transport::TokioChildProcess;
use rmcp::transport::child_process::which_command;
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use kraut_config::{McpConfig, McpServerConfig};

use crate::types::ToolResult;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

type ClientHandle = Arc<Mutex<RunningService<RoleClient, ()>>>;

/// Format a Claude Code–compatible MCP tool name: `mcp__<server>__<tool>`.
///
/// Any character other than ASCII alphanumeric, `_`, or `-` is replaced with `_`.
pub fn format_mcp_tool_name(server: &str, tool: &str) -> String {
    format!(
        "mcp__{}__{}",
        sanitize_segment(server),
        sanitize_segment(tool)
    )
}

fn sanitize_segment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Discovered MCP tool descriptor mapped to Anthropic tool naming and schema.
#[derive(Debug, Clone)]
pub struct McpToolSpec {
    pub full_name: String,
    pub server: String,
    pub tool_name: String,
    pub description: String,
    pub input_schema: Value,
}

impl McpToolSpec {
    /// Convert this tool spec into an Anthropic tool definition JSON object.
    pub fn to_anthropic_schema(&self) -> Value {
        json!({
            "name": self.full_name,
            "description": self.description,
            "input_schema": self.input_schema,
        })
    }
}

/// Connection status and tool count for a configured MCP server.
#[derive(Debug, Clone)]
pub struct McpServerStatus {
    pub name: String,
    pub connected: bool,
    pub tool_count: usize,
    pub error: Option<String>,
}

/// Runtime manager owning live MCP client connections and discovered tools.
pub struct McpRuntime {
    clients: BTreeMap<String, ClientHandle>,
    tools: Vec<McpToolSpec>,
    statuses: Vec<McpServerStatus>,
}

impl std::fmt::Debug for McpRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRuntime")
            .field("connected_servers", &self.clients.len())
            .field("tool_count", &self.tools.len())
            .field("statuses", &self.statuses)
            .finish()
    }
}

impl Default for McpRuntime {
    fn default() -> Self {
        Self::empty()
    }
}

impl McpRuntime {
    /// Create an empty runtime with no connected servers or tools.
    pub fn empty() -> Self {
        Self {
            clients: BTreeMap::new(),
            tools: Vec::new(),
            statuses: Vec::new(),
        }
    }

    /// Connect to all configured MCP servers concurrently (10s timeout per server)
    /// and discover their tools. Connection failures are recorded in `statuses`
    /// rather than failing startup.
    pub async fn connect_all(cfg: &McpConfig) -> Self {
        if cfg.mcp_servers.is_empty() {
            return Self::empty();
        }

        let futures = cfg
            .mcp_servers
            .iter()
            .map(|(name, server_cfg)| connect_one(name.clone(), server_cfg.clone()));

        let outcomes = join_all(futures).await;

        let mut clients = BTreeMap::new();
        let mut tools = Vec::new();
        let mut statuses = Vec::with_capacity(outcomes.len());

        for outcome in outcomes {
            match outcome {
                Ok((name, client, discovered)) => {
                    let tool_count = discovered.len();
                    clients.insert(name.clone(), Arc::new(Mutex::new(client)));
                    for tool in discovered {
                        let input_schema = tool.schema_as_json_value();
                        let description =
                            tool.description.as_deref().unwrap_or_default().to_string();
                        let full_name = format_mcp_tool_name(&name, tool.name.as_ref());
                        tools.push(McpToolSpec {
                            full_name,
                            server: name.clone(),
                            tool_name: tool.name.into_owned(),
                            description,
                            input_schema,
                        });
                    }
                    statuses.push(McpServerStatus {
                        name,
                        connected: true,
                        tool_count,
                        error: None,
                    });
                }
                Err((name, err)) => {
                    tracing::warn!(server = %name, error = %err, "Failed to connect MCP server");
                    statuses.push(McpServerStatus {
                        name,
                        connected: false,
                        tool_count: 0,
                        error: Some(err),
                    });
                }
            }
        }

        Self {
            clients,
            tools,
            statuses,
        }
    }

    /// Returns `true` if `name` uses the MCP tool prefix (`mcp__`).
    pub fn is_mcp_tool(name: &str) -> bool {
        name.starts_with("mcp__")
    }

    /// Return Anthropic tool schema JSON objects for all discovered MCP tools.
    pub fn tool_definitions(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(McpToolSpec::to_anthropic_schema)
            .collect()
    }

    /// Return all discovered MCP tool specs.
    pub fn tools(&self) -> &[McpToolSpec] {
        &self.tools
    }

    /// Return connection statuses for all configured MCP servers.
    pub fn statuses(&self) -> &[McpServerStatus] {
        &self.statuses
    }

    /// Execute an MCP tool by its `mcp__<server>__<tool>` full name.
    pub async fn call_tool(&self, full_name: &str, arguments: &Value) -> ToolResult {
        let Some(spec) = self.tools.iter().find(|t| t.full_name == full_name) else {
            return ToolResult {
                output: format!("Unknown MCP tool: {full_name}"),
                is_error: true,
                diff: None,
            };
        };

        let Some(handle) = self.clients.get(&spec.server) else {
            return ToolResult {
                output: format!("MCP server '{}' is not connected", spec.server),
                is_error: true,
                diff: None,
            };
        };

        let mut params = CallToolRequestParams::new(spec.tool_name.clone());
        match arguments {
            Value::Object(map) => {
                params = params.with_arguments(map.clone());
            }
            Value::Null => {}
            other => {
                return ToolResult {
                    output: format!(
                        "Invalid arguments for MCP tool '{full_name}': expected JSON object, got {other}"
                    ),
                    is_error: true,
                    diff: None,
                };
            }
        }

        // Clone the peer handle and release the lock before awaiting I/O so
        // concurrent tool calls to the same server do not block each other.
        let peer = {
            let guard = handle.lock().await;
            guard.peer().clone()
        };

        match peer.call_tool(params).await {
            Ok(result) => flatten_call_tool_result(&result),
            Err(err) => ToolResult {
                output: format!("MCP tool '{full_name}' failed: {err}"),
                is_error: true,
                diff: None,
            },
        }
    }

    /// Gracefully close all connected MCP sessions concurrently.
    pub async fn shutdown(self) {
        let shutdowns = self.clients.into_iter().map(|(name, handle)| async move {
            let outcome = tokio::time::timeout(SHUTDOWN_TIMEOUT, async {
                match Arc::try_unwrap(handle) {
                    Ok(mutex) => {
                        let service = mutex.into_inner();
                        let _ = service.cancel().await;
                    }
                    Err(shared) => {
                        let mut guard = shared.lock().await;
                        let _ = guard.close().await;
                    }
                }
            })
            .await;

            if outcome.is_err() {
                tracing::warn!(server = %name, "Timed out shutting down MCP server");
            }
        });

        join_all(shutdowns).await;
    }
}

async fn connect_one(
    name: String,
    cfg: McpServerConfig,
) -> std::result::Result<(String, RunningService<RoleClient, ()>, Vec<Tool>), (String, String)> {
    let result = match cfg {
        McpServerConfig::Stdio { command, args, env } => {
            connect_stdio(&name, &command, &args, &env).await
        }
        McpServerConfig::Http {
            transport: _,
            url,
            headers,
        } => connect_http(&name, &url, &headers).await,
    };

    match result {
        Ok((client, tools)) => Ok((name, client, tools)),
        Err(err) => Err((name, format!("{err:#}"))),
    }
}

async fn connect_stdio(
    name: &str,
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Result<(RunningService<RoleClient, ()>, Vec<Tool>)> {
    let mut cmd = which_command(command).unwrap_or_else(|_| tokio::process::Command::new(command));
    cmd.args(args).envs(env);

    // Silence server stderr so diagnostic logs do not corrupt the TUI.
    let (transport, _stderr) = TokioChildProcess::builder(cmd)
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn stdio MCP server '{name}' ({command})"))?;

    init_and_list_tools(name, transport).await
}

async fn connect_http(
    name: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<(RunningService<RoleClient, ()>, Vec<Tool>)> {
    let mut header_map = HashMap::with_capacity(headers.len());
    for (k, v) in headers {
        let header_name = HeaderName::from_bytes(k.as_bytes())
            .with_context(|| format!("invalid header name '{k}' for MCP server '{name}'"))?;
        let header_value = HeaderValue::from_str(v)
            .with_context(|| format!("invalid header value for '{k}' on MCP server '{name}'"))?;
        header_map.insert(header_name, header_value);
    }

    let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string());
    if !header_map.is_empty() {
        config = config.custom_headers(header_map);
    }

    let transport = StreamableHttpClientTransport::from_config(config);
    init_and_list_tools(name, transport).await
}

async fn init_and_list_tools<T, E, A>(
    name: &str,
    transport: T,
) -> Result<(RunningService<RoleClient, ()>, Vec<Tool>)>
where
    T: rmcp::transport::IntoTransport<RoleClient, E, A>,
    E: std::error::Error + Send + Sync + 'static,
{
    let result = tokio::time::timeout(CONNECT_TIMEOUT, async {
        let client = ()
            .serve(transport)
            .await
            .with_context(|| format!("handshake failed for MCP server '{name}'"))?;

        match client.peer().list_all_tools().await {
            Ok(tools) => Ok((client, tools)),
            Err(err) => {
                let _ = client.cancel().await;
                Err(err).with_context(|| format!("failed to list tools for MCP server '{name}'"))
            }
        }
    })
    .await;

    match result {
        Ok(inner) => inner,
        Err(_) => anyhow::bail!(
            "timed out after {}s connecting to MCP server '{name}'",
            CONNECT_TIMEOUT.as_secs()
        ),
    }
}

fn flatten_call_tool_result(result: &CallToolResult) -> ToolResult {
    let mut parts: Vec<String> = Vec::with_capacity(result.content.len());

    for block in &result.content {
        let text = match block {
            ContentBlock::Text(t) => t.text.clone(),
            ContentBlock::Image(img) => {
                format!(
                    "[image: {} ({} bytes base64)]",
                    img.mime_type,
                    img.data.len()
                )
            }
            ContentBlock::Audio(aud) => {
                format!(
                    "[audio: {} ({} bytes base64)]",
                    aud.mime_type,
                    aud.data.len()
                )
            }
            ContentBlock::Resource(emb) => match &emb.resource {
                ResourceContents::TextResourceContents { uri, text, .. } => {
                    format!("[resource: {uri}]\n{text}")
                }
                ResourceContents::BlobResourceContents {
                    uri,
                    mime_type,
                    blob,
                    ..
                } => {
                    let mime = mime_type.as_deref().unwrap_or("application/octet-stream");
                    format!(
                        "[resource blob: {uri} ({mime}, {} bytes base64)]",
                        blob.len()
                    )
                }
                _ => "[unsupported embedded resource]".to_string(),
            },
            ContentBlock::ResourceLink(res) => {
                format!("[resource link: {} ({})]", res.name, res.uri)
            }
            _ => "[unsupported content block]".to_string(),
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }

    if parts.is_empty()
        && let Some(structured) = &result.structured_content
    {
        if let Ok(pretty) = serde_json::to_string_pretty(structured) {
            parts.push(pretty);
        }
    }

    ToolResult {
        output: parts.join("\n"),
        is_error: result.is_error.unwrap_or(false),
        diff: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_mcp_tool_name_basic_and_sanitized() {
        assert_eq!(
            format_mcp_tool_name("github", "list_issues"),
            "mcp__github__list_issues"
        );
        assert_eq!(
            format_mcp_tool_name("my-server", "get-item"),
            "mcp__my-server__get-item"
        );
        assert_eq!(
            format_mcp_tool_name("my.server/v1", "read:file@2"),
            "mcp__my_server_v1__read_file_2"
        );
        assert_eq!(
            format_mcp_tool_name("server name", "tool!name"),
            "mcp__server_name__tool_name"
        );
    }

    #[test]
    fn test_to_anthropic_schema() {
        let spec = McpToolSpec {
            full_name: format_mcp_tool_name("fs", "read_file"),
            server: "fs".to_string(),
            tool_name: "read_file".to_string(),
            description: "Read a file from disk".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }),
        };

        let schema = spec.to_anthropic_schema();
        assert_eq!(schema["name"], "mcp__fs__read_file");
        assert_eq!(schema["description"], "Read a file from disk");
        assert_eq!(schema["input_schema"]["type"], "object");
        assert_eq!(schema["input_schema"]["required"], json!(["path"]));
    }

    #[test]
    fn test_is_mcp_tool() {
        assert!(McpRuntime::is_mcp_tool("mcp__github__list_issues"));
        assert!(McpRuntime::is_mcp_tool("mcp__a__b"));
        assert!(!McpRuntime::is_mcp_tool("Bash"));
        assert!(!McpRuntime::is_mcp_tool("mcp_single_underscore"));
        assert!(!McpRuntime::is_mcp_tool(""));
    }

    #[test]
    fn test_flatten_call_tool_result() {
        let res = CallToolResult::success(vec![
            ContentBlock::text("line 1"),
            ContentBlock::image("YWJj", "image/png"),
            ContentBlock::embedded_text("file:///a.txt", "hello"),
        ]);
        let tool_res = flatten_call_tool_result(&res);
        assert!(!tool_res.is_error);
        assert!(tool_res.diff.is_none());
        assert_eq!(
            tool_res.output,
            "line 1\n[image: image/png (4 bytes base64)]\n[resource: file:///a.txt]\nhello"
        );
    }

    #[tokio::test]
    async fn test_call_tool_unknown_returns_error() {
        let rt = McpRuntime::empty();
        let res = rt.call_tool("mcp__missing__tool", &json!({})).await;
        assert!(res.is_error);
        assert!(res.diff.is_none());
        assert!(res.output.contains("Unknown MCP tool"));
        assert!(res.output.contains("mcp__missing__tool"));
    }

    #[test]
    fn test_mcp_runtime_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<McpRuntime>();
    }
}
