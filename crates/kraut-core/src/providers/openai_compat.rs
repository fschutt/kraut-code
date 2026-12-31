use super::{
    ProviderError, StreamDelta, StreamRequest, StreamResponse, ThinkingMode, next_sse_frame,
};
use crate::types::{ContentBlock, Message, Role, Usage};
use futures::StreamExt;
use kraut_config::EffortLevel;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct OpenAiCompatProvider {
    http: Client,
    provider_id: String,
    api_key: Option<String>,
    endpoint_url: String,
    extra_headers: BTreeMap<String, String>,
    use_azure_key_header: bool,
}

impl OpenAiCompatProvider {
    pub fn new(
        provider_id: impl Into<String>,
        base_url: impl AsRef<str>,
        api_key: Option<String>,
        extra_headers: BTreeMap<String, String>,
        bearer_auth_override: Option<bool>,
    ) -> Self {
        let provider_id = provider_id.into();
        let endpoint_url = normalize_chat_completions_url(base_url.as_ref());
        let is_azure_host = provider_id == "azure"
            && (endpoint_url.contains(".openai.azure.com")
                || endpoint_url.contains("api-version="));
        let use_azure_key_header = match bearer_auth_override {
            Some(true) => false,
            Some(false) => is_azure_host,
            None => is_azure_host,
        };
        crate::ensure_tls_provider();
        Self {
            http: Client::new(),
            provider_id,
            api_key: api_key.filter(|k| !k.trim().is_empty()),
            endpoint_url,
            extra_headers,
            use_azure_key_header,
        }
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
        let body = build_openai_body(&self.provider_id, req);

        let mut http_req = self
            .http
            .post(&self.endpoint_url)
            .header("content-type", "application/json");

        if let Some(key) = &self.api_key {
            if self.use_azure_key_header {
                http_req = http_req.header("api-key", key);
            } else {
                http_req = http_req.header("authorization", format!("Bearer {key}"));
            }
        }

        if self.provider_id == "openrouter" {
            if !self
                .extra_headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("http-referer"))
            {
                http_req = http_req.header("HTTP-Referer", "https://krautcode.app");
            }
            if !self
                .extra_headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("x-title"))
            {
                http_req = http_req.header("X-Title", "Kraut Code");
            }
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
        let mut state = OpenAiStreamState::default();

        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            buf.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(frame) = next_sse_frame(&mut buf) {
                parse_openai_sse_frame(&self.provider_id, &frame, &mut state, &mut on_delta)?;
            }
        }

        if !buf.trim().is_empty() {
            parse_openai_sse_frame(&self.provider_id, &buf, &mut state, &mut on_delta)?;
        }

        Ok(state.finish())
    }
}

pub fn normalize_chat_completions_url(base: &str) -> String {
    let trimmed = base.trim();
    let (path, query) = match trimmed.split_once('?') {
        Some((p, q)) => (p.trim_end_matches('/'), Some(q)),
        None => (trimmed.trim_end_matches('/'), None),
    };
    let full_path = if path.ends_with("/chat/completions") {
        path.to_string()
    } else {
        format!("{path}/chat/completions")
    };
    match query {
        Some(q) => format!("{full_path}?{q}"),
        None => full_path,
    }
}

pub fn build_openai_messages(system: &str, messages: &[Message]) -> Vec<Value> {
    let mut out = Vec::new();
    if !system.is_empty() {
        out.push(json!({
            "role": "system",
            "content": system,
        }));
    }

    for msg in messages {
        match msg.role {
            Role::Assistant => {
                let mut text_parts = Vec::new();
                let mut tool_calls = Vec::new();
                for block in &msg.content {
                    match block {
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                text_parts.push(text.as_str());
                            }
                        }
                        ContentBlock::ToolUse { id, name, input } => {
                            let arguments =
                                serde_json::to_string(input).unwrap_or_else(|_| "{}".to_string());
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": arguments,
                                }
                            }));
                        }
                        ContentBlock::Thinking { .. } | ContentBlock::ToolResult { .. } => {}
                    }
                }
                let mut obj = json!({ "role": "assistant" });
                if !text_parts.is_empty() {
                    obj["content"] = json!(text_parts.join("\n"));
                } else if !tool_calls.is_empty() {
                    obj["content"] = Value::Null;
                } else {
                    obj["content"] = json!("");
                }
                if !tool_calls.is_empty() {
                    obj["tool_calls"] = Value::Array(tool_calls);
                }
                out.push(obj);
            }
            Role::User => {
                let mut text_parts = Vec::new();
                for block in &msg.content {
                    match block {
                        ContentBlock::ToolResult {
                            tool_use_id,
                            content,
                            ..
                        } => {
                            out.push(json!({
                                "role": "tool",
                                "tool_call_id": tool_use_id,
                                "content": content,
                            }));
                        }
                        ContentBlock::Text { text } => {
                            if !text.is_empty() {
                                text_parts.push(text.as_str());
                            }
                        }
                        ContentBlock::Thinking { .. } | ContentBlock::ToolUse { .. } => {}
                    }
                }
                if !text_parts.is_empty() {
                    out.push(json!({
                        "role": "user",
                        "content": text_parts.join("\n"),
                    }));
                }
            }
        }
    }

    out
}

pub fn build_openai_tools(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| {
            if t.get("type").and_then(Value::as_str) == Some("function")
                && t.get("function").is_some()
            {
                return t.clone();
            }
            let name = t.get("name").and_then(Value::as_str).unwrap_or("");
            let description = t.get("description").and_then(Value::as_str).unwrap_or("");
            let parameters = t
                .get("input_schema")
                .or_else(|| t.get("parameters"))
                .cloned()
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            json!({
                "type": "function",
                "function": {
                    "name": name,
                    "description": description,
                    "parameters": parameters,
                }
            })
        })
        .collect()
}

pub fn build_openai_body(provider_id: &str, req: &StreamRequest<'_>) -> Value {
    let mut messages = build_openai_messages(req.system, req.messages);

    // OpenRouter forwards Anthropic/Gemini prompt cache breakpoints when the system
    // message uses structured content blocks with `cache_control`.
    if provider_id == "openrouter"
        && (req.model.to_ascii_lowercase().contains("claude")
            || req.model.to_ascii_lowercase().contains("gemini"))
        && let Some(sys) = messages.first_mut()
        && sys.get("role").and_then(Value::as_str) == Some("system")
        && let Some(text) = sys
            .get("content")
            .and_then(Value::as_str)
            .map(str::to_string)
    {
        sys["content"] = json!([
            {
                "type": "text",
                "text": text,
                "cache_control": { "type": "ephemeral" }
            }
        ]);
    }

    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
    });

    let max_tok = req.max_tokens.unwrap_or(8_192);
    let is_openai_reasoning = provider_id == "openai" && is_openai_reasoning_model(req.model);
    if is_openai_reasoning {
        body["max_completion_tokens"] = json!(max_tok);
        if req.thinking_mode != ThinkingMode::Disabled {
            let effort = match req.effort {
                EffortLevel::Low => "low",
                EffortLevel::Medium => "medium",
                EffortLevel::High | EffortLevel::XHigh | EffortLevel::Max => "high",
            };
            body["reasoning_effort"] = json!(effort);
        }
    } else {
        body["max_tokens"] = json!(max_tok);
    }

    if !req.tools.is_empty() {
        body["tools"] = Value::Array(build_openai_tools(req.tools));
    }

    body
}

fn is_openai_reasoning_model(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.starts_with("gpt-5")
}

#[derive(Debug, Default)]
struct ToolCallBuilder {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Default)]
pub struct OpenAiStreamState {
    text: String,
    thinking: String,
    tool_calls: BTreeMap<usize, ToolCallBuilder>,
    stop_reason: Option<String>,
    usage: Usage,
}

impl OpenAiStreamState {
    pub fn finish(self) -> StreamResponse {
        let mut content = Vec::new();
        if !self.thinking.is_empty() {
            content.push(ContentBlock::Thinking {
                thinking: self.thinking,
                signature: None,
            });
        }
        if !self.text.is_empty() {
            content.push(ContentBlock::Text { text: self.text });
        }
        let has_tools = !self.tool_calls.is_empty();
        for (idx, tc) in self.tool_calls {
            let id = if tc.id.is_empty() {
                format!("call_{idx}")
            } else {
                tc.id
            };
            let input = if tc.arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&tc.arguments)
                    .unwrap_or_else(|_| json!({ "raw": tc.arguments }))
            };
            content.push(ContentBlock::ToolUse {
                id,
                name: tc.name,
                input,
            });
        }

        let stop_reason = if has_tools && self.stop_reason.as_deref() != Some("tool_use") {
            Some("tool_use".to_string())
        } else {
            self.stop_reason
        };

        StreamResponse {
            content,
            stop_reason,
            usage: self.usage,
        }
    }
}

pub fn parse_openai_sse_frame<F>(
    provider_id: &str,
    frame: &str,
    state: &mut OpenAiStreamState,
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

    if let Some(err) = val.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown streaming error");
        return Err(ProviderError::Parse {
            provider: provider_id.to_string(),
            message: msg.to_string(),
        });
    }

    if let Some(u) = val.get("usage").filter(|v| v.is_object()) {
        if let Some(pt) = u.get("prompt_tokens").and_then(Value::as_u64) {
            state.usage.input_tokens = pt;
        }
        if let Some(ct) = u.get("completion_tokens").and_then(Value::as_u64) {
            state.usage.output_tokens = ct;
        }
        if let Some(cached) = u
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64)
            .or_else(|| u.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        {
            state.usage.cache_read_input_tokens = cached;
        }
    }

    if let Some(choice) = val
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
    {
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
            let normalized = match fr {
                "tool_calls" | "function_call" => "tool_use",
                "stop" => "end_turn",
                "length" => "max_tokens",
                other => other,
            };
            state.stop_reason = Some(normalized.to_string());
        }

        if let Some(delta) = choice.get("delta") {
            let reasoning = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(Value::as_str);
            if let Some(r) = reasoning
                && !r.is_empty()
            {
                state.thinking.push_str(r);
                on_delta(StreamDelta::Thinking(r.to_string()));
            }

            if let Some(content) = delta.get("content").and_then(Value::as_str)
                && !content.is_empty()
            {
                state.text.push_str(content);
                on_delta(StreamDelta::Text(content.to_string()));
            }

            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for (pos, tc) in tool_calls.iter().enumerate() {
                    let idx = tc
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(pos as u64) as usize;
                    let entry = state.tool_calls.entry(idx).or_default();
                    if let Some(id) = tc.get("id").and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        entry.id = id.to_string();
                    }
                    if let Some(func) = tc.get("function") {
                        if let Some(name) = func.get("name").and_then(Value::as_str)
                            && !name.is_empty()
                        {
                            entry.name.push_str(name);
                        }
                        if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                            entry.arguments.push_str(args);
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_sse_reconstructs_text_thinking_tool_calls_and_usage() {
        let mut state = OpenAiStreamState::default();
        let mut deltas = Vec::new();
        let frames = [
            r#"data: {"choices":[{"delta":{"reasoning_content":"Let me check."}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"Reading file..."}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_abc","type":"function","function":{"name":"Read","arguments":"{\"file_"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"path\":\"src/main.rs\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"data: {"usage":{"prompt_tokens":120,"completion_tokens":45,"prompt_tokens_details":{"cached_tokens":30}}}"#,
            "data: [DONE]",
        ];

        for f in frames {
            parse_openai_sse_frame("openai", f, &mut state, &mut |d| deltas.push(d)).unwrap();
        }

        assert_eq!(deltas.len(), 2);
        let resp = state.finish();
        assert_eq!(resp.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(resp.usage.input_tokens, 120);
        assert_eq!(resp.usage.output_tokens, 45);
        assert_eq!(resp.usage.cache_read_input_tokens, 30);

        assert_eq!(resp.content.len(), 3);
        match &resp.content[0] {
            ContentBlock::Thinking { thinking, .. } => assert_eq!(thinking, "Let me check."),
            other => panic!("expected Thinking, got {other:?}"),
        }
        match &resp.content[1] {
            ContentBlock::Text { text } => assert_eq!(text, "Reading file..."),
            other => panic!("expected Text, got {other:?}"),
        }
        match &resp.content[2] {
            ContentBlock::ToolUse { id, name, input } => {
                assert_eq!(id, "call_abc");
                assert_eq!(name, "Read");
                assert_eq!(input["file_path"], "src/main.rs");
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }
    }

    #[test]
    fn openai_message_mapping_expands_tool_results() {
        let messages = vec![
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: "call_1".into(),
                    name: "Read".into(),
                    input: json!({ "file_path": "a.rs" }),
                }],
            },
            Message {
                role: Role::User,
                content: vec![
                    ContentBlock::ToolResult {
                        tool_use_id: "call_1".into(),
                        content: "fn main() {}".into(),
                        is_error: false,
                    },
                    ContentBlock::Text {
                        text: "Now explain it.".into(),
                    },
                ],
            },
        ];
        let mapped = build_openai_messages("You are helpful.", &messages);
        assert_eq!(mapped.len(), 4);
        assert_eq!(mapped[0]["role"], "system");
        assert_eq!(mapped[1]["role"], "assistant");
        assert_eq!(mapped[1]["tool_calls"][0]["id"], "call_1");
        assert_eq!(mapped[2]["role"], "tool");
        assert_eq!(mapped[2]["tool_call_id"], "call_1");
        assert_eq!(mapped[3]["role"], "user");
        assert_eq!(mapped[3]["content"], "Now explain it.");
    }
}
