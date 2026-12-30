use serde_json::{Deserializer, Value};
use std::path::PathBuf;

/// Compiles `schema_str` as a JSON Schema, extracts a JSON value from
/// `candidate_text` (plain JSON, fenced ```json code block, or embedded JSON
/// object/array), and validates it against the compiled schema.
pub fn compile_and_validate_json_schema(
    schema_str: &str,
    candidate_text: &str,
) -> Result<Value, String> {
    let schema: Value =
        serde_json::from_str(schema_str).map_err(|e| format!("invalid JSON schema: {e}"))?;
    let validator =
        jsonschema::validator_for(&schema).map_err(|e| format!("failed to compile schema: {e}"))?;

    let candidate = extract_json_value(candidate_text)
        .ok_or_else(|| "no valid JSON value found in assistant output".to_string())?;

    let errors = validator.iter_errors(&candidate).into_errors();
    if !errors.is_empty() {
        return Err(errors.to_string());
    }

    Ok(candidate)
}

fn extract_json_value(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Direct JSON parse.
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        return Some(val);
    }

    // 2. Fenced markdown code blocks (prefer ```json blocks first).
    let mut other_fences = Vec::new();
    for (lang, body) in extract_fenced_blocks(trimmed) {
        let body = body.trim();
        if lang.eq_ignore_ascii_case("json") {
            if let Ok(val) = serde_json::from_str::<Value>(body) {
                return Some(val);
            }
        } else {
            other_fences.push(body);
        }
    }
    for body in other_fences {
        if let Ok(val) = serde_json::from_str::<Value>(body) {
            return Some(val);
        }
    }

    // 3. Embedded JSON object or array within surrounding prose.
    for (idx, ch) in trimmed.char_indices() {
        if ch == '{' || ch == '[' {
            let slice = &trimmed[idx..];
            if let Some(Ok(val)) = Deserializer::from_str(slice).into_iter::<Value>().next() {
                return Some(val);
            }
        }
    }

    None
}

fn extract_fenced_blocks(text: &str) -> Vec<(&str, &str)> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(open_pos) = rest.find("```") {
        let after_open = &rest[open_pos + 3..];
        let Some(nl_pos) = after_open.find('\n') else {
            break;
        };
        let lang = after_open[..nl_pos].trim();
        let body_start = &after_open[nl_pos + 1..];
        let Some(close_pos) = body_start.find("```") else {
            break;
        };
        let body = &body_start[..close_pos];
        blocks.push((lang, body));
        rest = &body_start[close_pos + 3..];
    }
    blocks
}

/// Parses an autocompact window specification:
/// - `"auto"` -> `Ok(Some(default_window))`
/// - `"0"` or `"off"` -> `Ok(None)`
/// - integer `< 100_000` -> `Err(...)`
/// - integer `>= 100_000` -> `Ok(Some(n))`
pub fn parse_autocompact_window(spec: &str, default_window: u64) -> Result<Option<u64>, String> {
    let trimmed = spec.trim();
    if trimmed.eq_ignore_ascii_case("auto") {
        return Ok(Some(default_window));
    }
    if trimmed == "0" || trimmed.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    let parsed: u64 = trimmed.parse().map_err(|_| {
        format!(
            "invalid autocompact window '{trimmed}': expected 'auto', 'off', '0', or an integer >= 100000"
        )
    })?;
    if parsed < 100_000 {
        return Err(format!(
            "invalid autocompact window {parsed}: minimum is 100000 tokens (use '0' or 'off' to disable)"
        ));
    }
    Ok(Some(parsed))
}

/// Parses `file_id:relative_path` specs for `--file`.
pub fn parse_file_specs(specs: &[String]) -> Vec<(String, PathBuf)> {
    specs
        .iter()
        .filter_map(|raw| {
            let (id, path) = raw.split_once(':')?;
            let id = id.trim();
            let path = path.trim();
            if id.is_empty() || path.is_empty() {
                return None;
            }
            Some((id.to_string(), PathBuf::from(path)))
        })
        .collect()
}

/// Parses a single `--input-format stream-json` NDJSON line into a user prompt.
///
/// Accepts:
/// - Claude Code style: `{"type":"user","message":{"role":"user","content":"..."}}`
/// - Content block array: `{"type":"user","message":{"role":"user","content":[{"type":"text","text":"..."}]}}`
/// - Simple forms: `{"prompt":"..."}` or `{"text":"..."}`
pub fn parse_stream_json_user_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let obj = value.as_object()?;

    if let Some(kind) = obj.get("type").and_then(Value::as_str)
        && kind != "user"
    {
        return None;
    }

    if let Some(message) = obj.get("message").and_then(Value::as_object) {
        if let Some(role) = message.get("role").and_then(Value::as_str)
            && role != "user"
        {
            return None;
        }
        if let Some(content) = message.get("content")
            && let Some(text) = extract_content_text(content)
        {
            return Some(text);
        }
    }

    for key in ["prompt", "text"] {
        if let Some(text) = obj.get(key).and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            return Some(text.to_string());
        }
    }

    None
}

fn extract_content_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| {
                    let obj = block.as_object()?;
                    match obj.get("type").and_then(Value::as_str) {
                        Some("text") | None => obj.get("text").and_then(Value::as_str),
                        _ => None,
                    }
                })
                .filter(|t| !t.trim().is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER_SCHEMA: &str = r#"{
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "age": { "type": "integer", "minimum": 0 }
        },
        "required": ["name", "age"],
        "additionalProperties": false
    }"#;

    #[test]
    fn json_schema_valid_plain() {
        let val = compile_and_validate_json_schema(USER_SCHEMA, r#"{"name":"Ada","age":36}"#)
            .expect("should validate");
        assert_eq!(val["name"], "Ada");
        assert_eq!(val["age"], 36);
    }

    #[test]
    fn json_schema_extracts_fenced_block() {
        let text = "Here is the output:\n```json\n{\"name\": \"Grace\", \"age\": 85}\n```\nDone.";
        let val = compile_and_validate_json_schema(USER_SCHEMA, text).expect("should extract");
        assert_eq!(val["name"], "Grace");
    }

    #[test]
    fn json_schema_extracts_embedded_object() {
        let text = r#"Result: {"name": "Linus", "age": 55} (verified)"#;
        let val = compile_and_validate_json_schema(USER_SCHEMA, text).expect("should extract");
        assert_eq!(val["name"], "Linus");
    }

    #[test]
    fn json_schema_reports_validation_errors() {
        let err = compile_and_validate_json_schema(USER_SCHEMA, r#"{"age": -2}"#)
            .expect_err("should fail validation");
        assert!(err.contains("name"), "expected missing 'name' error: {err}");
        assert!(
            err.contains("minimum") || err.contains("-2"),
            "expected minimum error: {err}"
        );
    }

    #[test]
    fn json_schema_rejects_invalid_schema_and_missing_json() {
        assert!(compile_and_validate_json_schema("{not json", "{}").is_err());
        assert!(compile_and_validate_json_schema(USER_SCHEMA, "no json here").is_err());
    }

    #[test]
    fn autocompact_window_variants() {
        assert_eq!(parse_autocompact_window("auto", 200_000), Ok(Some(200_000)));
        assert_eq!(parse_autocompact_window("AUTO", 150_000), Ok(Some(150_000)));
        assert_eq!(parse_autocompact_window("0", 200_000), Ok(None));
        assert_eq!(parse_autocompact_window("off", 200_000), Ok(None));
        assert_eq!(
            parse_autocompact_window("100000", 200_000),
            Ok(Some(100_000))
        );
        assert_eq!(
            parse_autocompact_window("250000", 200_000),
            Ok(Some(250_000))
        );
        assert!(parse_autocompact_window("99999", 200_000).is_err());
        assert!(parse_autocompact_window("500", 200_000).is_err());
        assert!(parse_autocompact_window("bogus", 200_000).is_err());
    }

    #[test]
    fn file_specs_parsing() {
        let specs = vec![
            "id1:src/main.rs".to_string(),
            "doc: docs/guide.md".to_string(),
            "missing_colon".to_string(),
            ":empty_id".to_string(),
            "empty_path:".to_string(),
        ];
        assert_eq!(
            parse_file_specs(&specs),
            vec![
                ("id1".to_string(), PathBuf::from("src/main.rs")),
                ("doc".to_string(), PathBuf::from("docs/guide.md")),
            ]
        );
    }

    #[test]
    fn stream_json_user_line_variants() {
        let plain = r#"{"type":"user","message":{"role":"user","content":"hello"}}"#;
        assert_eq!(parse_stream_json_user_line(plain).as_deref(), Some("hello"));

        let blocks = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"one"},{"type":"image","source":{}},{"type":"text","text":"two"}]}}"#;
        assert_eq!(
            parse_stream_json_user_line(blocks).as_deref(),
            Some("one\ntwo")
        );

        assert_eq!(
            parse_stream_json_user_line(r#"{"prompt":"hi"}"#).as_deref(),
            Some("hi")
        );
        assert_eq!(
            parse_stream_json_user_line(r#"{"text":"yo"}"#).as_deref(),
            Some("yo")
        );
        assert_eq!(
            parse_stream_json_user_line(r#"{"type":"system","text":"ignore"}"#),
            None
        );
        assert_eq!(
            parse_stream_json_user_line(
                r#"{"type":"user","message":{"role":"assistant","content":"ignore"}}"#
            ),
            None
        );
        assert_eq!(parse_stream_json_user_line("   "), None);
        assert_eq!(parse_stream_json_user_line("{bad json"), None);
    }
}
