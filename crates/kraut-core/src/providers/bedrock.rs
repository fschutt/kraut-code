//! Native Amazon Bedrock Runtime provider using the Converse API.
//!
//! Supports two auth modes:
//! - **Bearer token**: `AWS_BEARER_TOKEN_BEDROCK` (`Authorization: Bearer ...`)
//! - **AWS SigV4** (directly reusing `azlin-storage::sigv4::sign`, zero duplicated crypto):
//!   `AWS_ACCESS_KEY_ID` + `AWS_SECRET_ACCESS_KEY` (+ optional `AWS_SESSION_TOKEN`).
//!
//! Region resolves from `AWS_REGION`, then `AWS_DEFAULT_REGION`, defaulting to `"us-east-1"`.

use super::{ProviderError, StreamDelta, StreamRequest, StreamResponse};
use crate::types::{ContentBlock, Role, Usage};
use azul_storage::sigv4::{SigningParams, sha256_hex, sign};
use chrono::Utc;
use reqwest::Client;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Authentication material for Amazon Bedrock Runtime.
#[derive(Clone)]
pub enum BedrockAuth {
    BearerToken(String),
    SigV4 {
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    },
}

impl BedrockAuth {
    /// Reads Bedrock auth from explicit key or standard AWS environment variables.
    pub fn from_env(explicit_key: Option<String>) -> Option<Self> {
        if let Some(tok) = explicit_key
            .or_else(|| std::env::var("AWS_BEARER_TOKEN_BEDROCK").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            return Some(Self::BearerToken(tok));
        }
        let access_key_id = std::env::var("AWS_ACCESS_KEY_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let secret_access_key = std::env::var("AWS_SECRET_ACCESS_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let session_token = std::env::var("AWS_SESSION_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Some(Self::SigV4 {
            access_key_id,
            secret_access_key,
            session_token,
        })
    }
}

/// Resolves the AWS region for Bedrock Runtime.
pub fn resolve_bedrock_region() -> String {
    std::env::var("AWS_REGION")
        .or_else(|_| std::env::var("AWS_DEFAULT_REGION"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "us-east-1".to_string())
}

#[derive(Clone)]
pub struct BedrockProvider {
    http: Client,
    provider_id: String,
    region: String,
    host: String,
    auth: BedrockAuth,
    extra_headers: BTreeMap<String, String>,
}

impl BedrockProvider {
    pub fn new(region: String, auth: BedrockAuth, extra_headers: BTreeMap<String, String>) -> Self {
        let host = format!("bedrock-runtime.{region}.amazonaws.com");
        crate::ensure_tls_provider();
        Self {
            http: Client::new(),
            provider_id: "bedrock".to_string(),
            region,
            host,
            auth,
            extra_headers,
        }
    }

    pub fn provider_id(&self) -> &str {
        &self.provider_id
    }

    pub fn region(&self) -> &str {
        &self.region
    }

    /// Builds the Bedrock Converse JSON payload from a [`StreamRequest`].
    pub fn build_converse_body(req: &StreamRequest<'_>) -> Value {
        let mut messages = Vec::with_capacity(req.messages.len());
        for m in req.messages {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let mut content = Vec::new();
            for block in &m.content {
                match block {
                    ContentBlock::Text { text } if !text.is_empty() => {
                        content.push(json!({ "text": text }));
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        content.push(json!({
                            "toolUse": {
                                "toolUseId": id,
                                "name": name,
                                "input": input,
                            }
                        }));
                    }
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content: text,
                        is_error,
                    } => {
                        content.push(json!({
                            "toolResult": {
                                "toolUseId": tool_use_id,
                                "content": [{ "text": text }],
                                "status": if *is_error { "error" } else { "success" },
                            }
                        }));
                    }
                    _ => {}
                }
            }
            if !content.is_empty() {
                messages.push(json!({ "role": role, "content": content }));
            }
        }

        let mut body = json!({
            "messages": messages,
            "inferenceConfig": {
                "maxTokens": req.max_tokens.unwrap_or(4096),
            }
        });
        if !req.system.trim().is_empty() {
            body["system"] = json!([{ "text": req.system }]);
        }
        if !req.tools.is_empty() {
            let tool_specs: Vec<Value> = req
                .tools
                .iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?;
                    let desc = t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("Tool");
                    let schema = t
                        .get("input_schema")
                        .cloned()
                        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                    Some(json!({
                        "toolSpec": {
                            "name": name,
                            "description": desc,
                            "inputSchema": { "json": schema },
                        }
                    }))
                })
                .collect();
            if !tool_specs.is_empty() {
                body["toolConfig"] = json!({ "tools": tool_specs });
            }
        }
        body
    }

    /// Calls Bedrock Runtime `/model/{model}/converse` with Bearer or SigV4 auth.
    pub async fn stream_message<F>(
        &self,
        req: &StreamRequest<'_>,
        mut on_delta: F,
    ) -> Result<StreamResponse, ProviderError>
    where
        F: FnMut(StreamDelta) + Send,
    {
        let encoded_model = encode_model_id_segment(req.model);
        let canonical_uri = format!("/model/{encoded_model}/converse");
        let url = format!("https://{}{canonical_uri}", self.host);
        let body = Self::build_converse_body(req);
        let body_bytes = serde_json::to_vec(&body).map_err(|e| ProviderError::Parse {
            provider: self.provider_id.clone(),
            message: format!("serialize bedrock request failed: {e}"),
        })?;

        let mut http_req = self
            .http
            .post(&url)
            .header("content-type", "application/json");
        for (k, v) in &self.extra_headers {
            http_req = http_req.header(k.as_str(), v.as_str());
        }

        match &self.auth {
            BedrockAuth::BearerToken(token) => {
                http_req = http_req.bearer_auth(token);
            }
            BedrockAuth::SigV4 {
                access_key_id,
                secret_access_key,
                session_token,
            } => {
                let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
                let payload_hash = sha256_hex(&body_bytes);
                let mut sign_headers = vec![
                    ("host".to_string(), self.host.clone()),
                    ("content-type".to_string(), "application/json".to_string()),
                    ("x-amz-date".to_string(), amz_date.clone()),
                    ("x-amz-content-sha256".to_string(), payload_hash.clone()),
                ];
                if let Some(tok) = session_token {
                    sign_headers.push(("x-amz-security-token".to_string(), tok.clone()));
                }
                let signed = sign(
                    &SigningParams {
                        access_key_id,
                        secret_access_key,
                        region: &self.region,
                        service: "bedrock",
                        amz_date: &amz_date,
                    },
                    "POST",
                    &canonical_uri,
                    &[],
                    &sign_headers,
                    &payload_hash,
                );
                http_req = http_req
                    .header("x-amz-date", amz_date)
                    .header("x-amz-content-sha256", payload_hash)
                    .header("authorization", signed.authorization);
                if let Some(tok) = session_token {
                    http_req = http_req.header("x-amz-security-token", tok.as_str());
                }
            }
        }

        let resp = http_req.body(body_bytes).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(ProviderError::Status {
                provider: self.provider_id.clone(),
                status: status.as_u16(),
                body: text,
            });
        }

        let val: Value = serde_json::from_str(&text).map_err(|e| ProviderError::Parse {
            provider: self.provider_id.clone(),
            message: format!("invalid bedrock JSON response: {e}"),
        })?;
        parse_converse_response(&val, &mut on_delta)
    }
}

fn encode_model_id_segment(model: &str) -> String {
    let mut out = String::with_capacity(model.len());
    for b in model.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            other => {
                out.push('%');
                out.push_str(&format!("{other:02X}"));
            }
        }
    }
    out
}

fn parse_converse_response<F>(
    val: &Value,
    on_delta: &mut F,
) -> Result<StreamResponse, ProviderError>
where
    F: FnMut(StreamDelta),
{
    let mut content = Vec::new();
    if let Some(blocks) = val
        .get("output")
        .and_then(|o| o.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    {
        for b in blocks {
            if let Some(t) = b.get("text").and_then(Value::as_str) {
                on_delta(StreamDelta::Text(t.to_string()));
                content.push(ContentBlock::Text {
                    text: t.to_string(),
                });
            } else if let Some(tu) = b.get("toolUse") {
                let id = tu
                    .get("toolUseId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let name = tu
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let input = tu.get("input").cloned().unwrap_or_else(|| json!({}));
                content.push(ContentBlock::ToolUse { id, name, input });
            }
        }
    }
    let usage = val.get("usage");
    Ok(StreamResponse {
        content,
        stop_reason: val
            .get("stopReason")
            .and_then(Value::as_str)
            .map(str::to_string),
        usage: Usage {
            input_tokens: usage
                .and_then(|u| u.get("inputTokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            output_tokens: usage
                .and_then(|u| u.get("outputTokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_read_input_tokens: usage
                .and_then(|u| u.get("cacheReadInputTokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_creation_input_tokens: usage
                .and_then(|u| u.get("cacheWriteInputTokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;
    use kraut_config::EffortLevel;

    #[test]
    fn encodes_model_id_and_builds_converse_payload() {
        assert_eq!(
            encode_model_id_segment("anthropic.claude-3-5-sonnet:0"),
            "anthropic.claude-3-5-sonnet%3A0"
        );
        let msgs = vec![Message::user_text("hi")];
        let tools = vec![json!({
            "name": "Read",
            "description": "Read a file",
            "input_schema": { "type": "object", "properties": { "path": { "type": "string" } } }
        })];
        let req = StreamRequest::new(
            "anthropic.claude-haiku-4-5",
            "Be brief.",
            &msgs,
            &tools,
            EffortLevel::Low,
        );
        let body = BedrockProvider::build_converse_body(&req);
        assert_eq!(body["system"][0]["text"], "Be brief.");
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"][0]["text"], "hi");
        assert_eq!(body["toolConfig"]["tools"][0]["toolSpec"]["name"], "Read");
    }

    #[test]
    fn parses_converse_text_and_usage_and_signs_sigv4_via_azlin_storage() {
        let mut streamed = String::new();
        let val = json!({
            "output": { "message": { "content": [{ "text": "BEDROCK_OK" }] } },
            "stopReason": "end_turn",
            "usage": { "inputTokens": 12, "outputTokens": 3 }
        });
        let resp = parse_converse_response(&val, &mut |d| {
            if let StreamDelta::Text(t) = d {
                streamed.push_str(&t);
            }
        })
        .expect("parse response");
        assert_eq!(streamed, "BEDROCK_OK");
        assert_eq!(resp.usage.input_tokens, 12);
        assert_eq!(resp.usage.output_tokens, 3);

        let payload_hash = sha256_hex(b"{}");
        let signed = sign(
            &SigningParams {
                access_key_id: "AKIAEXAMPLE",
                secret_access_key: "SECRETEXAMPLE",
                region: "eu-central-1",
                service: "bedrock",
                amz_date: "20261231T020000Z",
            },
            "POST",
            "/model/anthropic.claude-haiku-4-5/converse",
            &[],
            &[
                (
                    "host".into(),
                    "bedrock-runtime.eu-central-1.amazonaws.com".into(),
                ),
                ("x-amz-date".into(), "20261231T020000Z".into()),
                ("x-amz-content-sha256".into(), payload_hash.clone()),
            ],
            &payload_hash,
        );
        assert!(signed.authorization.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20261231/eu-central-1/bedrock/aws4_request"
        ));
    }
}
