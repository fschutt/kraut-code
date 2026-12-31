use crate::types::{ContentBlock, Message, Role, Usage};
use futures::StreamExt;
use kraut_config::EffortLevel;
use reqwest::Client;
use serde_json::{Value, json};
use thiserror::Error;

const DEFAULT_ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("API error {status}: {body}")]
    Status { status: u16, body: String },
    #[error("stream parse error: {0}")]
    Parse(String),
}

#[derive(Debug, Clone)]
pub struct StreamResponse {
    pub content: Vec<ContentBlock>,
    pub stop_reason: Option<String>,
    pub usage: Usage,
}

#[derive(Clone)]
pub struct AnthropicClient {
    http: Client,
    api_key: String,
    base_url: String,
    betas: Vec<String>,
}

impl AnthropicClient {
    pub fn new(api_key: String, base_url: Option<String>, betas: Vec<String>) -> Self {
        crate::ensure_tls_provider();
        Self {
            http: Client::new(),
            api_key,
            base_url: base_url.unwrap_or_else(|| {
                std::env::var("ANTHROPIC_BASE_URL")
                    .map(|u| format!("{}/v1/messages", u.trim_end_matches('/')))
                    .unwrap_or_else(|_| DEFAULT_ANTHROPIC_URL.to_string())
            }),
            betas,
        }
    }

    pub async fn stream_message<F>(
        &self,
        model: &str,
        system: &str,
        messages: &[Message],
        tools: &[Value],
        effort: EffortLevel,
        mut on_delta: F,
    ) -> Result<StreamResponse, ApiError>
    where
        F: FnMut(StreamDelta) + Send,
    {
        let api_messages: Vec<Value> = messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                };
                json!({
                    "role": role,
                    "content": m.content,
                })
            })
            .collect();

        let thinking_budget = effort.thinking_budget_tokens();
        let max_tokens = thinking_budget.map(|b| b + 16_384).unwrap_or(8_192);

        let mut body = json!({
            "model": model,
            "max_tokens": max_tokens,
            "stream": true,
            "system": [
                {
                    "type": "text",
                    "text": system,
                    "cache_control": { "type": "ephemeral" }
                }
            ],
            "messages": api_messages,
        });

        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
        }
        if let Some(budget) = thinking_budget {
            body["thinking"] = json!({
                "type": "enabled",
                "budget_tokens": budget,
            });
        }

        let mut req = self
            .http
            .post(&self.base_url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json");

        if !self.betas.is_empty() {
            req = req.header("anthropic-beta", self.betas.join(","));
        }

        let resp = req.json(&body).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(ApiError::Status {
                status: status.as_u16(),
                body: text,
            });
        }

        let mut stream = resp.bytes_stream();
        let mut buf = String::new();
        let mut blocks: Vec<BlockBuilder> = Vec::new();
        let mut stop_reason: Option<String> = None;
        let mut usage = Usage::default();

        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            buf.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(idx) = buf.find("\n\n") {
                let frame = buf[..idx].to_string();
                buf = buf[idx + 2..].to_string();
                parse_sse_frame(
                    &frame,
                    &mut blocks,
                    &mut stop_reason,
                    &mut usage,
                    &mut on_delta,
                )?;
            }
        }

        if !buf.trim().is_empty() {
            parse_sse_frame(
                &buf,
                &mut blocks,
                &mut stop_reason,
                &mut usage,
                &mut on_delta,
            )?;
        }

        let content = blocks.into_iter().map(BlockBuilder::finish).collect();
        Ok(StreamResponse {
            content,
            stop_reason,
            usage,
        })
    }
}

pub enum StreamDelta {
    Text(String),
    Thinking(String),
}

enum BlockBuilder {
    Text(String),
    Thinking {
        thinking: String,
        signature: Option<String>,
    },
    ToolUse {
        id: String,
        name: String,
        json_buf: String,
    },
}

impl BlockBuilder {
    fn finish(self) -> ContentBlock {
        match self {
            Self::Text(text) => ContentBlock::Text { text },
            Self::Thinking {
                thinking,
                signature,
            } => ContentBlock::Thinking {
                thinking,
                signature,
            },
            Self::ToolUse { id, name, json_buf } => {
                let input = if json_buf.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&json_buf).unwrap_or_else(|_| json!({ "raw": json_buf }))
                };
                ContentBlock::ToolUse { id, name, input }
            }
        }
    }
}

fn parse_sse_frame<F>(
    frame: &str,
    blocks: &mut Vec<BlockBuilder>,
    stop_reason: &mut Option<String>,
    usage: &mut Usage,
    on_delta: &mut F,
) -> Result<(), ApiError>
where
    F: FnMut(StreamDelta),
{
    let mut data_lines = Vec::new();
    for line in frame.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(d) = line.strip_prefix("data:") {
            data_lines.push(d.trim_start());
        }
    }
    if data_lines.is_empty() {
        return Ok(());
    }
    let payload = data_lines.join("\n");
    if payload == "[DONE]" {
        return Ok(());
    }
    let val: Value =
        serde_json::from_str(&payload).map_err(|e| ApiError::Parse(format!("{e}: {payload}")))?;
    let event_type = val.get("type").and_then(Value::as_str).unwrap_or("");

    match event_type {
        "message_start" => {
            if let Some(u) = val.pointer("/message/usage") {
                usage.input_tokens += u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
                usage.cache_read_input_tokens += u
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                usage.cache_creation_input_tokens += u
                    .get("cache_creation_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
            }
        }
        "content_block_start" => {
            let idx = val
                .get("index")
                .and_then(Value::as_u64)
                .unwrap_or(blocks.len() as u64) as usize;
            let cb = val.get("content_block").unwrap_or(&Value::Null);
            let builder = match cb.get("type").and_then(Value::as_str).unwrap_or("") {
                "thinking" => BlockBuilder::Thinking {
                    thinking: String::new(),
                    signature: None,
                },
                "tool_use" => BlockBuilder::ToolUse {
                    id: cb
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: cb
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    json_buf: String::new(),
                },
                _ => BlockBuilder::Text(String::new()),
            };
            while blocks.len() <= idx {
                blocks.push(BlockBuilder::Text(String::new()));
            }
            blocks[idx] = builder;
        }
        "content_block_delta" => {
            let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let delta = val.get("delta").unwrap_or(&Value::Null);
            if let Some(block) = blocks.get_mut(idx) {
                match (
                    delta.get("type").and_then(Value::as_str).unwrap_or(""),
                    block,
                ) {
                    ("text_delta", BlockBuilder::Text(t)) => {
                        if let Some(s) = delta.get("text").and_then(Value::as_str) {
                            t.push_str(s);
                            on_delta(StreamDelta::Text(s.to_string()));
                        }
                    }
                    ("thinking_delta", BlockBuilder::Thinking { thinking, .. }) => {
                        if let Some(s) = delta.get("thinking").and_then(Value::as_str) {
                            thinking.push_str(s);
                            on_delta(StreamDelta::Thinking(s.to_string()));
                        }
                    }
                    ("signature_delta", BlockBuilder::Thinking { signature, .. }) => {
                        if let Some(s) = delta.get("signature").and_then(Value::as_str) {
                            *signature = Some(s.to_string());
                        }
                    }
                    ("input_json_delta", BlockBuilder::ToolUse { json_buf, .. }) => {
                        if let Some(s) = delta.get("partial_json").and_then(Value::as_str) {
                            json_buf.push_str(s);
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(sr) = val.pointer("/delta/stop_reason").and_then(Value::as_str) {
                *stop_reason = Some(sr.to_string());
            }
            if let Some(out_tok) = val.pointer("/usage/output_tokens").and_then(Value::as_u64) {
                usage.output_tokens = out_tok;
            }
        }
        "error" => {
            let msg = val
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("unknown streaming error");
            return Err(ApiError::Parse(msg.to_string()));
        }
        _ => {}
    }
    Ok(())
}
