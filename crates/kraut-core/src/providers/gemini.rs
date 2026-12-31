use super::{
    ProviderError, StreamDelta, StreamRequest, StreamResponse, ThinkingMode, next_sse_frame,
};
use crate::types::{ContentBlock, Message, Role, Usage};
use futures::StreamExt;
use reqwest::Client;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

const DEFAULT_GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

#[derive(Clone)]
pub struct GeminiProvider {
    http: Client,
    provider_id: String,
    api_key: String,
    base_url: String,
    extra_headers: BTreeMap<String, String>,
}

impl GeminiProvider {
    pub fn new(
        api_key: String,
        base_url: Option<String>,
        extra_headers: BTreeMap<String, String>,
    ) -> Self {
        let base = base_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_GEMINI_BASE.to_string());
        crate::ensure_tls_provider();
        Self {
            http: Client::new(),
            provider_id: "gemini".to_string(),
            api_key,
            base_url: base.trim().trim_end_matches('/').to_string(),
            extra_headers,
        }
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn endpoint_url_for(&self, model: &str) -> String {
        let model_id = model.strip_prefix("models/").unwrap_or(model);
        format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, model_id
        )
    }

    pub async fn stream_message<F>(
        &self,
        req: &StreamRequest<'_>,
        mut on_delta: F,
    ) -> Result<StreamResponse, ProviderError>
    where
        F: FnMut(StreamDelta) + Send,
    {
        let url = self.endpoint_url_for(req.model);
        let body = build_gemini_body(req);

        let mut http_req = self
            .http
            .post(&url)
            .header("content-type", "application/json")
            .header("x-goog-api-key", &self.api_key);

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
        let mut state = GeminiStreamState::default();

        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            buf.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(frame) = next_sse_frame(&mut buf) {
                parse_gemini_sse_frame(&self.provider_id, &frame, &mut state, &mut on_delta)?;
            }
        }

        if !buf.trim().is_empty() {
            parse_gemini_sse_frame(&self.provider_id, &buf, &mut state, &mut on_delta)?;
        }

        Ok(state.finish())
    }
}

pub fn build_gemini_body(req: &StreamRequest<'_>) -> Value {
    let mut tool_names: HashMap<&str, &str> = HashMap::new();
    for msg in req.messages {
        for block in &msg.content {
            if let ContentBlock::ToolUse { id, name, .. } = block {
                tool_names.insert(id.as_str(), name.as_str());
            }
        }
    }

    let contents = build_gemini_contents(req.messages, &tool_names);
    let mut body = json!({ "contents": contents });

    if !req.system.is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": req.system }]
        });
    }

    if !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                let name = t.get("name").and_then(Value::as_str).unwrap_or("");
                let description = t.get("description").and_then(Value::as_str).unwrap_or("");
                let schema = t
                    .get("input_schema")
                    .or_else(|| t.get("parameters"))
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                json!({
                    "name": name,
                    "description": description,
                    "parameters": clean_schema_for_gemini(schema),
                })
            })
            .collect();
        body["tools"] = json!([{ "functionDeclarations": decls }]);
    }

    let mut gen_cfg = Map::new();
    if let Some(max_tok) = req.max_tokens {
        gen_cfg.insert("maxOutputTokens".to_string(), json!(max_tok));
    }
    match req.thinking_mode {
        ThinkingMode::Disabled => {
            gen_cfg.insert("thinkingConfig".to_string(), json!({ "thinkingBudget": 0 }));
        }
        ThinkingMode::Enabled | ThinkingMode::Adaptive => {
            if let Some(budget) = req
                .thinking_budget_override
                .or_else(|| req.effort.thinking_budget_tokens())
            {
                gen_cfg.insert(
                    "thinkingConfig".to_string(),
                    json!({
                        "thinkingBudget": budget,
                        "includeThoughts": true,
                    }),
                );
            }
        }
    }
    if !gen_cfg.is_empty() {
        body["generationConfig"] = Value::Object(gen_cfg);
    }

    body
}

fn build_gemini_contents(messages: &[Message], tool_names: &HashMap<&str, &str>) -> Vec<Value> {
    let mut contents = Vec::new();
    for msg in messages {
        let role = match msg.role {
            Role::User => "user",
            Role::Assistant => "model",
        };
        let mut parts = Vec::new();
        for block in &msg.content {
            match block {
                ContentBlock::Text { text } => {
                    if !text.is_empty() {
                        parts.push(json!({ "text": text }));
                    }
                }
                ContentBlock::Thinking {
                    thinking,
                    signature,
                } => {
                    if !thinking.is_empty() {
                        let mut p = json!({
                            "text": thinking,
                            "thought": true,
                        });
                        if let Some(sig) = signature {
                            p["thoughtSignature"] = json!(sig);
                        }
                        parts.push(p);
                    }
                }
                ContentBlock::ToolUse { name, input, .. } => {
                    parts.push(json!({
                        "functionCall": {
                            "name": name,
                            "args": input,
                        }
                    }));
                }
                ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                } => {
                    let name = tool_names
                        .get(tool_use_id.as_str())
                        .copied()
                        .unwrap_or(tool_use_id.as_str());
                    let mut response = json!({
                        "name": name,
                        "content": content,
                    });
                    if *is_error {
                        response["is_error"] = json!(true);
                    }
                    parts.push(json!({
                        "functionResponse": {
                            "name": name,
                            "response": response,
                        }
                    }));
                }
            }
        }
        if !parts.is_empty() {
            contents.push(json!({
                "role": role,
                "parts": parts,
            }));
        }
    }
    contents
}

fn clean_schema_for_gemini(val: Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if matches!(k.as_str(), "$schema" | "additionalProperties") {
                    continue;
                }
                out.insert(k, clean_schema_for_gemini(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(clean_schema_for_gemini).collect()),
        other => other,
    }
}

#[derive(Debug, Default)]
pub struct GeminiStreamState {
    text: String,
    thinking: String,
    thought_signature: Option<String>,
    tool_uses: Vec<ContentBlock>,
    stop_reason: Option<String>,
    usage: Usage,
}

impl GeminiStreamState {
    pub fn finish(self) -> StreamResponse {
        let mut content = Vec::new();
        if !self.thinking.is_empty() {
            content.push(ContentBlock::Thinking {
                thinking: self.thinking,
                signature: self.thought_signature,
            });
        }
        if !self.text.is_empty() {
            content.push(ContentBlock::Text { text: self.text });
        }
        let has_tools = !self.tool_uses.is_empty();
        content.extend(self.tool_uses);

        let stop_reason = if has_tools {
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

pub fn parse_gemini_sse_frame<F>(
    provider_id: &str,
    frame: &str,
    state: &mut GeminiStreamState,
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

    if let Some(um) = val.get("usageMetadata") {
        if let Some(pt) = um.get("promptTokenCount").and_then(Value::as_u64) {
            state.usage.input_tokens = pt;
        }
        let cand_tok = um
            .get("candidatesTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let thought_tok = um
            .get("thoughtsTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if cand_tok > 0 || thought_tok > 0 {
            state.usage.output_tokens = cand_tok + thought_tok;
        }
        if let Some(cached) = um.get("cachedContentTokenCount").and_then(Value::as_u64) {
            state.usage.cache_read_input_tokens = cached;
        }
    }

    if let Some(cand) = val
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
    {
        if let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) {
            for part in parts {
                let is_thought = part
                    .get("thought")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(sig) = part.get("thoughtSignature").and_then(Value::as_str) {
                    state.thought_signature = Some(sig.to_string());
                }
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if is_thought {
                        if !text.is_empty() {
                            state.thinking.push_str(text);
                            on_delta(StreamDelta::Thinking(text.to_string()));
                        }
                    } else if !text.is_empty() {
                        state.text.push_str(text);
                        on_delta(StreamDelta::Text(text.to_string()));
                    }
                } else if let Some(fc) = part.get("functionCall") {
                    let name = fc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                    let id = fc
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("gemini_call_{}", state.tool_uses.len()));
                    state.tool_uses.push(ContentBlock::ToolUse {
                        id,
                        name,
                        input: args,
                    });
                }
            }
        }

        if let Some(fr) = cand.get("finishReason").and_then(Value::as_str) {
            let normalized = match fr {
                "STOP" => "end_turn",
                "MAX_TOKENS" => "max_tokens",
                other => other,
            };
            state.stop_reason = Some(normalized.to_string());
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kraut_config::EffortLevel;

    #[test]
    fn gemini_payload_maps_tools_and_function_responses() {
        let messages = vec![
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: "t1".into(),
                    name: "Bash".into(),
                    input: json!({ "command": "ls" }),
                }],
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "t1".into(),
                    content: "Cargo.toml\nsrc".into(),
                    is_error: false,
                }],
            },
        ];
        let tools = vec![json!({
            "name": "Bash",
            "description": "Run shell command",
            "input_schema": {
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "command": { "type": "string" }
                }
            }
        })];
        let req = StreamRequest::new(
            "gemini-2.5-pro",
            "System text",
            &messages,
            &tools,
            EffortLevel::Medium,
        );
        let body = build_gemini_body(&req);

        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "System text");
        assert_eq!(body["tools"][0]["functionDeclarations"][0]["name"], "Bash");
        assert!(
            body["tools"][0]["functionDeclarations"][0]["parameters"]
                .get("$schema")
                .is_none()
        );
        assert_eq!(body["contents"][0]["role"], "model");
        assert_eq!(
            body["contents"][0]["parts"][0]["functionCall"]["name"],
            "Bash"
        );
        assert_eq!(body["contents"][1]["role"], "user");
        assert_eq!(
            body["contents"][1]["parts"][0]["functionResponse"]["name"],
            "Bash"
        );
        assert_eq!(
            body["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            4_096
        );
    }

    #[test]
    fn gemini_sse_parses_thoughts_text_function_call_and_usage() {
        let mut state = GeminiStreamState::default();
        let mut deltas = Vec::new();
        let frames = [
            r#"data: {"candidates":[{"content":{"parts":[{"text":"Thinking step","thought":true,"thoughtSignature":"sig123"}]}}]}"#,
            r#"data: {"candidates":[{"content":{"parts":[{"text":"Let me inspect."}]}}]}"#,
            r#"data: {"candidates":[{"content":{"parts":[{"functionCall":{"name":"Read","args":{"file_path":"lib.rs"}}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":80,"candidatesTokenCount":20,"thoughtsTokenCount":15,"cachedContentTokenCount":10}}"#,
        ];

        for f in frames {
            parse_gemini_sse_frame("gemini", f, &mut state, &mut |d| deltas.push(d)).unwrap();
        }

        assert_eq!(deltas.len(), 2);
        let resp = state.finish();
        assert_eq!(resp.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(resp.usage.input_tokens, 80);
        assert_eq!(resp.usage.output_tokens, 35);
        assert_eq!(resp.usage.cache_read_input_tokens, 10);

        match &resp.content[0] {
            ContentBlock::Thinking {
                thinking,
                signature,
            } => {
                assert_eq!(thinking, "Thinking step");
                assert_eq!(signature.as_deref(), Some("sig123"));
            }
            other => panic!("expected Thinking, got {other:?}"),
        }
        match &resp.content[1] {
            ContentBlock::Text { text } => assert_eq!(text, "Let me inspect."),
            other => panic!("expected Text, got {other:?}"),
        }
        match &resp.content[2] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Read");
                assert_eq!(input["file_path"], "lib.rs");
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }
    }
}
