use super::{
    ProviderError, StreamDelta, StreamRequest, StreamResponse, ThinkingMode, next_sse_frame,
};
use crate::types::{ContentBlock, Role, Usage};
use futures::StreamExt;
use kraut_config::EffortLevel;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DEFAULT_ANTHROPIC_BASE: &str = "https://api.anthropic.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const FAST_MODE_BETA: &str = "fast-mode-2026-02-01";

#[derive(Clone)]
pub struct AnthropicProvider {
    http: Client,
    provider_id: String,
    api_key: String,
    endpoint_url: String,
    betas: Vec<String>,
    bearer_auth: bool,
    extra_headers: BTreeMap<String, String>,
}

impl AnthropicProvider {
    pub fn new(
        api_key: String,
        base_url: Option<String>,
        betas: Vec<String>,
        bearer_auth: bool,
        extra_headers: BTreeMap<String, String>,
    ) -> Self {
        let base = base_url
            .or_else(|| std::env::var("ANTHROPIC_BASE_URL").ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_ANTHROPIC_BASE.to_string());
        crate::ensure_tls_provider();
        Self {
            http: Client::new(),
            provider_id: "anthropic".to_string(),
            api_key,
            endpoint_url: normalize_messages_url(&base),
            betas,
            bearer_auth,
            extra_headers,
        }
    }

    pub fn with_provider_id(mut self, provider_id: impl Into<String>) -> Self {
        self.provider_id = provider_id.into();
        self
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn endpoint_url(&self) -> &str {
        &self.endpoint_url
    }

    pub async fn stream_message<F>(
        &self,
        req: &StreamRequest<'_>,
        mut on_delta: F,
    ) -> Result<StreamResponse, ProviderError>
    where
        F: FnMut(StreamDelta) + Send,
    {
        let body = build_anthropic_body(req);

        let mut http_req = self
            .http
            .post(&self.endpoint_url)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json");

        if self.bearer_auth {
            http_req = http_req.header("authorization", format!("Bearer {}", self.api_key));
        } else {
            http_req = http_req.header("x-api-key", &self.api_key);
        }

        let mut betas: Vec<String> = self.betas.clone();
        for b in req.betas {
            if !betas.contains(b) {
                betas.push(b.clone());
            }
        }
        if req.fast_mode && !betas.iter().any(|b| b == FAST_MODE_BETA) {
            betas.push(FAST_MODE_BETA.to_string());
        }
        if !betas.is_empty() {
            http_req = http_req.header("anthropic-beta", betas.join(","));
        }

        for (k, v) in &self.extra_headers {
            http_req = http_req.header(k, v);
        }

        let resp = http_req.json(&body).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(ProviderError::Status {
                provider: self.provider_id.clone(),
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

            while let Some(frame) = next_sse_frame(&mut buf) {
                parse_anthropic_sse_frame(
                    &self.provider_id,
                    &frame,
                    &mut blocks,
                    &mut stop_reason,
                    &mut usage,
                    &mut on_delta,
                )?;
            }
        }

        if !buf.trim().is_empty() {
            parse_anthropic_sse_frame(
                &self.provider_id,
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

pub fn normalize_messages_url(base: &str) -> String {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.ends_with("/v1/messages") || trimmed.ends_with("/messages") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/messages")
    } else {
        format!("{trimmed}/v1/messages")
    }
}

fn messages_to_anthropic_values(messages: &[crate::types::Message]) -> Vec<Value> {
    messages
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
        .collect()
}

pub fn build_anthropic_body(req: &StreamRequest<'_>) -> Value {
    let cache_ctrl = match req.cache_ttl {
        Some("1h") => json!({ "type": "ephemeral", "ttl": "1h" }),
        _ => json!({ "type": "ephemeral" }),
    };

    let mut api_messages: Vec<Value> = messages_to_anthropic_values(req.messages);

    // Rolling multi-turn prompt cache breakpoint on the latest prior message
    // (gives up to 90% discount on re-sent conversation history & tool outputs).
    if api_messages.len() >= 2 {
        let target_idx = api_messages.len() - 2;
        if let Some(content) = api_messages[target_idx]
            .get_mut("content")
            .and_then(Value::as_array_mut)
            && let Some(last_block) = content.last_mut().and_then(Value::as_object_mut)
        {
            last_block.insert("cache_control".to_string(), cache_ctrl.clone());
        }
    }

    let enabled_budget = match req.thinking_mode {
        ThinkingMode::Enabled => req
            .thinking_budget_override
            .or_else(|| req.effort.thinking_budget_tokens()),
        ThinkingMode::Adaptive | ThinkingMode::Disabled => None,
    };

    let mut max_tokens = req
        .max_tokens
        .unwrap_or_else(|| enabled_budget.map(|b| b + 16_384).unwrap_or(8_192));
    if let Some(budget) = enabled_budget
        && max_tokens <= budget
    {
        max_tokens = budget + 4_096;
    }

    let mut body = json!({
        "model": req.model,
        "max_tokens": max_tokens,
        "stream": true,
        "messages": api_messages,
    });

    if !req.system.is_empty() {
        body["system"] = json!([
            {
                "type": "text",
                "text": req.system,
                "cache_control": cache_ctrl.clone()
            }
        ]);
    }

    if !req.tools.is_empty() {
        let mut tools = req.tools.to_vec();
        // Cache breakpoint on the last tool definition caches the entire tool schema block.
        if let Some(last_tool) = tools.last_mut().and_then(Value::as_object_mut) {
            last_tool.insert("cache_control".to_string(), cache_ctrl.clone());
        }
        body["tools"] = Value::Array(tools);
    }

    match req.thinking_mode {
        ThinkingMode::Enabled => {
            if let Some(budget) = enabled_budget {
                let mut thinking = json!({
                    "type": "enabled",
                    "budget_tokens": budget,
                });
                if let Some(display) = req.thinking_display
                    && !display.trim().is_empty()
                {
                    thinking["display"] = json!(display.trim());
                }
                body["thinking"] = thinking;
            }
        }
        ThinkingMode::Adaptive => {
            let mut thinking = json!({ "type": "adaptive" });
            if let Some(display) = req.thinking_display
                && !display.trim().is_empty()
            {
                thinking["display"] = json!(display.trim());
            }
            body["thinking"] = thinking;
        }
        ThinkingMode::Disabled => {}
    }

    if req.thinking_mode == ThinkingMode::Adaptive || req.task_budget.is_some() {
        let mut output_config = json!({});
        if req.thinking_mode == ThinkingMode::Adaptive {
            let effort_str = match req.effort {
                EffortLevel::Low => "low",
                EffortLevel::Medium => "medium",
                EffortLevel::High => "high",
                EffortLevel::XHigh | EffortLevel::Max => "max",
            };
            output_config["effort"] = json!(effort_str);
        }
        if let Some(total) = req.task_budget {
            output_config["task_budget"] = json!({
                "type": "tokens",
                "total": total,
            });
        }
        body["output_config"] = output_config;
    }

    if req.fast_mode {
        body["speed"] = json!("fast");
    }

    body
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

fn parse_anthropic_sse_frame<F>(
    provider_id: &str,
    frame: &str,
    blocks: &mut Vec<BlockBuilder>,
    stop_reason: &mut Option<String>,
    usage: &mut Usage,
    on_delta: &mut F,
) -> Result<(), ProviderError>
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
    let val: Value = serde_json::from_str(&payload).map_err(|e| ProviderError::Parse {
        provider: provider_id.to_string(),
        message: format!("{e}: {payload}"),
    })?;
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
                            match signature {
                                Some(existing) => existing.push_str(s),
                                None => *signature = Some(s.to_string()),
                            }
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
            return Err(ProviderError::Parse {
                provider: provider_id.to_string(),
                message: msg.to_string(),
            });
        }
        _ => {}
    }
    Ok(())
}
