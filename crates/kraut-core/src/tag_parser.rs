use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::types::ContentBlock;

const CONTROL_TOKENS: &[&str] = &[
    "<end_of_turn>model",
    "<start_of_turn>",
    "<end_of_turn>",
    "<|im_end|>",
    "<|im_start|>",
    "<|eot_id|>",
    "<|end_of_text|>",
];

const REASONING_TAGS: &[&str] = &["think", "thought", "reasoning"];
const TOOL_WRAPPER_TAGS: &[&str] = &["tool_call", "function_call"];
const OPEN_WEIGHT_FAMILIES: &[&str] = &[
    "gemma", "qwen", "llama", "mistral", "phi", "hermes", "deepseek",
];
const MAX_PARSE_DEPTH: usize = 32;

/// Parse raw assistant text containing optional reasoning tags, tool-call tags,
/// and chat-template control tokens into structured `ContentBlock` values.
///
/// Tool calls are only emitted as `ContentBlock::ToolUse` when the extracted name
/// matches an entry in `known_tools` (case-insensitive, canonicalized to the
/// registered name). Unknown tool names and malformed tool tags are preserved as
/// literal text so documentation examples never trigger accidental execution.
pub fn parse_raw_assistant_text(raw: &str, known_tools: &[String]) -> Vec<ContentBlock> {
    let mut blocks = Vec::new();
    let mut text_buf = String::new();
    let mut pos = 0;

    while pos < raw.len() {
        let rest = &raw[pos..];
        let Some(candidate) = find_next_candidate(raw, pos) else {
            text_buf.push_str(rest);
            break;
        };

        if candidate.start > pos {
            text_buf.push_str(&raw[pos..candidate.start]);
        }

        match candidate.kind {
            CandidateKind::Reasoning { tag, content_start } => {
                let close_pat = format!("</{tag}>");
                let after = &raw[content_start..];
                let (inner, next_pos) = if let Some(rel_end) = find_ascii_ci(after, &close_pat) {
                    (&after[..rel_end], content_start + rel_end + close_pat.len())
                } else {
                    // Unclosed reasoning tag (e.g. stream truncated mid-thought).
                    (after, raw.len())
                };

                flush_text(&mut text_buf, &mut blocks);
                let cleaned = strip_control_tokens(inner).trim().to_string();
                if !cleaned.is_empty() {
                    blocks.push(ContentBlock::Thinking {
                        thinking: cleaned,
                        signature: None,
                    });
                }
                pos = next_pos;
            }
            CandidateKind::ToolJsonOrXml { tag, content_start } => {
                let close_pat = format!("</{tag}>");
                let after = &raw[content_start..];
                let Some(rel_end) = find_ascii_ci(after, &close_pat) else {
                    // Unclosed tool tag: keep as literal text to avoid running partial calls.
                    text_buf.push_str(&raw[candidate.start..]);
                    break;
                };
                let inner = &after[..rel_end];
                let next_pos = content_start + rel_end + close_pat.len();

                let calls = parse_tool_tag_body(inner, known_tools);
                if calls.is_empty() {
                    text_buf.push_str(&raw[candidate.start..next_pos]);
                } else {
                    flush_text(&mut text_buf, &mut blocks);
                    blocks.extend(calls);
                }
                pos = next_pos;
            }
            CandidateKind::FunctionCallsWrapper { content_start } => {
                let close_pat = "</function_calls>";
                let after = &raw[content_start..];
                let Some(rel_end) = find_ascii_ci(after, close_pat) else {
                    text_buf.push_str(&raw[candidate.start..]);
                    break;
                };
                let inner = &after[..rel_end];
                let next_pos = content_start + rel_end + close_pat.len();

                let calls = parse_xml_invokes(inner, known_tools);
                if calls.is_empty() {
                    text_buf.push_str(&raw[candidate.start..next_pos]);
                } else {
                    flush_text(&mut text_buf, &mut blocks);
                    blocks.extend(calls);
                }
                pos = next_pos;
            }
            CandidateKind::XmlInvoke { open_tag_end } => {
                let Some((call, next_pos)) =
                    parse_single_xml_invoke(raw, candidate.start, open_tag_end, known_tools)
                else {
                    let close_pat = "</invoke>";
                    let after = &raw[open_tag_end..];
                    if let Some(rel_end) = find_ascii_ci(after, close_pat) {
                        let end = open_tag_end + rel_end + close_pat.len();
                        text_buf.push_str(&raw[candidate.start..end]);
                        pos = end;
                    } else {
                        text_buf.push_str(&raw[candidate.start..]);
                        break;
                    }
                    continue;
                };
                flush_text(&mut text_buf, &mut blocks);
                blocks.push(call);
                pos = next_pos;
            }
            CandidateKind::FencedToolCall { content_start } => {
                let after = &raw[content_start..];
                let Some((inner, consumed)) = find_closing_fence(after) else {
                    text_buf.push_str(&raw[candidate.start..]);
                    break;
                };
                let next_pos = content_start + consumed;
                let calls = parse_tool_json_payload(inner, known_tools);
                if calls.is_empty() {
                    text_buf.push_str(&raw[candidate.start..next_pos]);
                } else {
                    flush_text(&mut text_buf, &mut blocks);
                    blocks.extend(calls);
                }
                pos = next_pos;
            }
            CandidateKind::GemmaCall {
                name_start,
                name_end,
                brace_start,
            } => {
                let Some(brace_end) = find_matching_brace(raw, brace_start) else {
                    text_buf.push_str(&raw[candidate.start..]);
                    break;
                };
                let next_pos = brace_end + 1;
                let raw_name = &raw[name_start..name_end];
                let body = &raw[brace_start..=brace_end];

                if let (Some(canonical), Some(input)) = (
                    canonicalize_tool_name(raw_name, known_tools),
                    parse_gemma_object(body),
                ) {
                    flush_text(&mut text_buf, &mut blocks);
                    blocks.push(ContentBlock::ToolUse {
                        id: next_tool_use_id(),
                        name: canonical,
                        input,
                    });
                } else {
                    text_buf.push_str(&raw[candidate.start..next_pos]);
                }
                pos = next_pos;
            }
        }
    }

    flush_text(&mut text_buf, &mut blocks);
    blocks
}

/// Normalize response blocks returned by any model provider.
///
/// Always extracts reasoning tags (`<think>`, `<thought>`, `<reasoning>`) into
/// `ContentBlock::Thinking` and strips special chat-template control tokens from
/// text and thinking blocks. If the response already contains native
/// `ContentBlock::ToolUse` blocks, tagged tool calls in text are left untouched;
/// otherwise tagged tool calls matching `known_tools` are also promoted to
/// `ContentBlock::ToolUse`.
pub fn normalize_response_blocks(
    blocks: Vec<ContentBlock>,
    known_tools: &[String],
) -> Vec<ContentBlock> {
    let has_native_tool_use = blocks
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolUse { .. }));

    let effective_tools: &[String] = if has_native_tool_use {
        &[]
    } else {
        known_tools
    };

    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        match block {
            ContentBlock::Text { text } => {
                out.extend(parse_raw_assistant_text(&text, effective_tools));
            }
            ContentBlock::Thinking {
                thinking,
                signature,
            } => {
                let cleaned = strip_control_tokens(&thinking).trim().to_string();
                if !cleaned.is_empty() {
                    out.push(ContentBlock::Thinking {
                        thinking: cleaned,
                        signature,
                    });
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Returns `true` when the provider/model combination benefits from a system
/// prompt instructing the model to emit `<tool_call>` JSON blocks.
pub fn needs_text_tool_prompt(provider_id: &str, model_id: &str) -> bool {
    let provider = provider_id.trim().to_ascii_lowercase();
    let model = model_id.trim().to_ascii_lowercase();

    if matches!(provider.as_str(), "huggingface" | "ollama" | "lmstudio") {
        return true;
    }

    let is_local_host = matches!(
        provider.as_str(),
        "local" | "llamacpp" | "llama.cpp" | "vllm" | "sglang" | "openai_compat" | "custom"
    ) || model.starts_with("hf:")
        || model.starts_with("ollama:")
        || model.starts_with("lmstudio:")
        || model.starts_with("local:");

    if !is_local_host {
        return false;
    }

    OPEN_WEIGHT_FAMILIES.iter().any(|fam| model.contains(fam))
}

/// Build a compact, model-friendly system-prompt block teaching `<tool_call>`
/// JSON syntax with the exact registered tool names and parameter schemas.
pub fn build_text_tool_instructions(tool_defs: &[Value]) -> String {
    let mut entries = Vec::new();
    for def in tool_defs {
        let Some(name) = def
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let desc = def
            .get("description")
            .and_then(Value::as_str)
            .map(collapse_whitespace)
            .unwrap_or_default();

        let schema = def
            .get("input_schema")
            .or_else(|| def.get("parameters"))
            .cloned()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}}));

        let compact_schema = serde_json::to_string(&schema)
            .unwrap_or_else(|_| "{\"type\":\"object\",\"properties\":{}}".to_string());

        if desc.is_empty() {
            entries.push(format!("- {name}\n  parameters: {compact_schema}"));
        } else {
            entries.push(format!("- {name}: {desc}\n  parameters: {compact_schema}"));
        }
    }

    if entries.is_empty() {
        return String::new();
    }

    format!(
        "## Tool Calling Format\n\n\
         When you need to call a tool, emit one `<tool_call>` block per invocation containing valid JSON:\n\n\
         <tool_call>{{\"name\": \"ToolName\", \"arguments\": {{\"param\": \"value\"}}}}</tool_call>\n\n\
         Rules:\n\
         - Use exact tool names listed below and valid JSON inside `<tool_call>...</tool_call>`.\n\
         - You may emit multiple `<tool_call>...</tool_call>` blocks in a single turn.\n\
         - Stop after emitting tool calls and wait for the tool results.\n\n\
         Available tools:\n{}",
        entries.join("\n")
    )
}

#[derive(Debug)]
struct Candidate {
    start: usize,
    kind: CandidateKind,
}

#[derive(Debug)]
enum CandidateKind {
    Reasoning {
        tag: &'static str,
        content_start: usize,
    },
    ToolJsonOrXml {
        tag: &'static str,
        content_start: usize,
    },
    FunctionCallsWrapper {
        content_start: usize,
    },
    XmlInvoke {
        open_tag_end: usize,
    },
    FencedToolCall {
        content_start: usize,
    },
    GemmaCall {
        name_start: usize,
        name_end: usize,
        brace_start: usize,
    },
}

fn find_next_candidate(raw: &str, from: usize) -> Option<Candidate> {
    let slice = &raw[from..];
    let mut best: Option<Candidate> = None;

    let mut consider = |cand: Candidate| {
        if best.as_ref().is_none_or(|cur| cand.start < cur.start) {
            best = Some(cand);
        }
    };

    for &tag in REASONING_TAGS {
        if let Some((rel_start, rel_content)) = find_open_tag(slice, tag) {
            consider(Candidate {
                start: from + rel_start,
                kind: CandidateKind::Reasoning {
                    tag,
                    content_start: from + rel_content,
                },
            });
        }
    }

    for &tag in TOOL_WRAPPER_TAGS {
        if let Some((rel_start, rel_content)) = find_open_tag(slice, tag) {
            consider(Candidate {
                start: from + rel_start,
                kind: CandidateKind::ToolJsonOrXml {
                    tag,
                    content_start: from + rel_content,
                },
            });
        }
    }

    if let Some((rel_start, rel_content)) = find_open_tag(slice, "function_calls") {
        consider(Candidate {
            start: from + rel_start,
            kind: CandidateKind::FunctionCallsWrapper {
                content_start: from + rel_content,
            },
        });
    }

    if let Some((rel_start, rel_open_end)) = find_invoke_open_tag(slice) {
        consider(Candidate {
            start: from + rel_start,
            kind: CandidateKind::XmlInvoke {
                open_tag_end: from + rel_open_end,
            },
        });
    }

    if let Some((rel_start, rel_content)) = find_fenced_tool_call_start(slice) {
        consider(Candidate {
            start: from + rel_start,
            kind: CandidateKind::FencedToolCall {
                content_start: from + rel_content,
            },
        });
    }

    if let Some((rel_start, name_start, name_end, brace_start)) = find_gemma_call_start(raw, from) {
        consider(Candidate {
            start: rel_start,
            kind: CandidateKind::GemmaCall {
                name_start,
                name_end,
                brace_start,
            },
        });
    }

    best
}

/// Find `<tag>` (with optional whitespace before `>`) case-insensitively.
fn find_open_tag(haystack: &str, tag_lower: &str) -> Option<(usize, usize)> {
    let prefix = format!("<{tag_lower}");
    let mut search_from = 0;
    while search_from < haystack.len() {
        let rel = find_ascii_ci(&haystack[search_from..], &prefix)?;
        let start = search_from + rel;
        let mut cursor = start + prefix.len();
        let bytes = haystack.as_bytes();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'>' {
            return Some((start, cursor + 1));
        }
        search_from = start + 1;
    }
    None
}

/// Find `<invoke ...>` with attributes, case-insensitively.
fn find_invoke_open_tag(haystack: &str) -> Option<(usize, usize)> {
    let mut search_from = 0;
    while search_from < haystack.len() {
        let rel = find_ascii_ci(&haystack[search_from..], "<invoke")?;
        let start = search_from + rel;
        let after_name = start + "<invoke".len();
        let bytes = haystack.as_bytes();
        if after_name >= bytes.len() {
            return None;
        }
        let next = bytes[after_name];
        if !next.is_ascii_whitespace() && next != b'>' {
            search_from = after_name;
            continue;
        }
        if let Some(gt_rel) = find_tag_close(haystack, after_name) {
            return Some((start, gt_rel + 1));
        }
        return None;
    }
    None
}

/// Find the closing `>` of an XML opening tag, skipping quoted attribute values.
fn find_tag_close(s: &str, from: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = from;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Find opening fenced block ```` ```tool_call\n ```` (case-insensitive language tag).
fn find_fenced_tool_call_start(haystack: &str) -> Option<(usize, usize)> {
    let mut search_from = 0;
    while search_from < haystack.len() {
        let rel = find_ascii_ci(&haystack[search_from..], "```tool_call")?;
        let start = search_from + rel;
        let mut cursor = start + "```tool_call".len();
        let bytes = haystack.as_bytes();
        while cursor < bytes.len() && (bytes[cursor] == b' ' || bytes[cursor] == b'\t') {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'\r' {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'\n' {
            return Some((start, cursor + 1));
        }
        search_from = start + 3;
    }
    None
}

/// Find closing ```` ``` ```` fence on its own line (or EOF-terminated line),
/// returning `(inner_slice, bytes_consumed_from_start)`.
fn find_closing_fence(after_open: &str) -> Option<(&str, usize)> {
    let mut offset = 0;
    while offset < after_open.len() {
        let line_end_rel = after_open[offset..].find('\n');
        let line_end = line_end_rel.map_or(after_open.len(), |r| offset + r);
        let line = after_open[offset..line_end].trim();
        if line == "```" {
            let consumed = line_end_rel.map_or(after_open.len(), |r| offset + r + 1);
            return Some((&after_open[..offset], consumed));
        }
        match line_end_rel {
            Some(r) => offset += r + 1,
            None => break,
        }
    }
    None
}

/// Find Gemma-style `call:ToolName{...}` starting at or after `from`.
fn find_gemma_call_start(raw: &str, from: usize) -> Option<(usize, usize, usize, usize)> {
    let bytes = raw.as_bytes();
    let mut search_from = from;
    while search_from < raw.len() {
        let rel = find_ascii_ci(&raw[search_from..], "call:")?;
        let start = search_from + rel;

        // Avoid matching words/URLs like `recall:Foo{...}` or `http://call:Foo{...}`.
        if start > 0 {
            let prev = bytes[start - 1];
            if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'/' {
                search_from = start + 5;
                continue;
            }
        }

        let name_start = start + 5;
        let mut cursor = name_start;
        while cursor < bytes.len()
            && (bytes[cursor].is_ascii_alphanumeric()
                || bytes[cursor] == b'_'
                || bytes[cursor] == b'-')
        {
            cursor += 1;
        }
        let name_end = cursor;
        if name_end == name_start {
            search_from = name_start;
            continue;
        }
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'{' {
            return Some((start, name_start, name_end, cursor));
        }
        search_from = name_end;
    }
    None
}

/// Find the byte index of the closing `}` matching the `{` at `open_idx`,
/// respecting quoted strings and backslash escapes.
fn find_matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;

    for (i, &b) in bytes.iter().enumerate().skip(open_idx) {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            continue;
        }

        match b {
            b'"' | b'\'' => quote = Some(b),
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_tool_tag_body(inner: &str, known_tools: &[String]) -> Vec<ContentBlock> {
    let xml_calls = parse_xml_invokes(inner, known_tools);
    if !xml_calls.is_empty() {
        return xml_calls;
    }
    if let Some(glm_call) = parse_glm_arg_call(inner, known_tools) {
        return vec![glm_call];
    }
    parse_tool_json_payload(inner, known_tools)
}

/// Parse GLM-4.7 / GLM-5.3 native raw tool-call format:
/// `<tool_call>ToolName<arg_key>k</arg_key><arg_value>v</arg_value></tool_call>`
/// (also supports zero-argument calls like `<tool_call>ToolName</tool_call>`).
fn parse_glm_arg_call(inner: &str, known_tools: &[String]) -> Option<ContentBlock> {
    let cleaned = strip_control_tokens(inner);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.starts_with('{') || trimmed.starts_with('[') {
        return None;
    }

    let (raw_name, rest) = match find_ascii_ci(trimmed, "<arg_key>") {
        Some(idx) => (trimmed[..idx].trim(), &trimmed[idx..]),
        None => {
            if trimmed.contains(char::is_whitespace) || trimmed.contains('<') {
                return None;
            }
            (trimmed, "")
        }
    };

    let canonical = canonicalize_tool_name(raw_name, known_tools)?;
    let mut map = serde_json::Map::new();
    let mut cursor = rest;
    while let Some(k_start) = find_ascii_ci(cursor, "<arg_key>") {
        let after_k = &cursor[k_start + "<arg_key>".len()..];
        let k_end = find_ascii_ci(after_k, "</arg_key>")?;
        let key = after_k[..k_end].trim();
        let after_k_close = &after_k[k_end + "</arg_key>".len()..];
        let v_start = find_ascii_ci(after_k_close, "<arg_value>")?;
        let after_v = &after_k_close[v_start + "<arg_value>".len()..];
        let v_end = find_ascii_ci(after_v, "</arg_value>")?;
        let raw_val = &after_v[..v_end];
        if !key.is_empty() {
            map.insert(key.to_string(), parse_xml_param_value(raw_val));
        }
        cursor = &after_v[v_end + "</arg_value>".len()..];
    }

    Some(ContentBlock::ToolUse {
        id: next_tool_use_id(),
        name: canonical,
        input: Value::Object(map),
    })
}

fn parse_tool_json_payload(inner: &str, known_tools: &[String]) -> Vec<ContentBlock> {
    let cleaned = strip_control_tokens(inner);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };

    match val {
        Value::Object(_) => parse_tool_call_value(&val, known_tools)
            .into_iter()
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| parse_tool_call_value(item, known_tools))
            .collect(),
        _ => Vec::new(),
    }
}

fn parse_tool_call_value(val: &Value, known_tools: &[String]) -> Option<ContentBlock> {
    let obj = val.as_object()?;
    let raw_name = obj.get("name")?.as_str()?;
    let canonical = canonicalize_tool_name(raw_name, known_tools)?;

    let raw_args = obj
        .get("arguments")
        .or_else(|| obj.get("input"))
        .or_else(|| obj.get("parameters"));

    let input = match raw_args {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(_)) => raw_args.cloned()?,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                json!({})
            } else {
                let parsed: Value = serde_json::from_str(trimmed).ok()?;
                if !parsed.is_object() {
                    return None;
                }
                parsed
            }
        }
        Some(_) => return None,
    };

    Some(ContentBlock::ToolUse {
        id: next_tool_use_id(),
        name: canonical,
        input,
    })
}

fn parse_xml_invokes(inner: &str, known_tools: &[String]) -> Vec<ContentBlock> {
    let mut calls = Vec::new();
    let mut pos = 0;
    while pos < inner.len() {
        let Some((rel_start, rel_open_end)) = find_invoke_open_tag(&inner[pos..]) else {
            break;
        };
        let abs_start = pos + rel_start;
        let abs_open_end = pos + rel_open_end;
        if let Some((call, next_pos)) =
            parse_single_xml_invoke(inner, abs_start, abs_open_end, known_tools)
        {
            calls.push(call);
            pos = next_pos;
        } else if let Some(rel_end) = find_ascii_ci(&inner[abs_open_end..], "</invoke>") {
            pos = abs_open_end + rel_end + "</invoke>".len();
        } else {
            break;
        }
    }
    calls
}

fn parse_single_xml_invoke(
    raw: &str,
    open_start: usize,
    open_end: usize,
    known_tools: &[String],
) -> Option<(ContentBlock, usize)> {
    let open_tag = &raw[open_start..open_end];
    let after = &raw[open_end..];
    let rel_close = find_ascii_ci(after, "</invoke>")?;
    let body = &after[..rel_close];
    let next_pos = open_end + rel_close + "</invoke>".len();

    let raw_name = extract_xml_attr(open_tag, "name")?;
    let canonical = canonicalize_tool_name(&raw_name, known_tools)?;
    let input = parse_xml_parameters(body);

    Some((
        ContentBlock::ToolUse {
            id: next_tool_use_id(),
            name: canonical,
            input,
        },
        next_pos,
    ))
}

fn parse_xml_parameters(body: &str) -> Value {
    let mut map = Map::new();
    let mut pos = 0;

    while pos < body.len() {
        let Some(rel_start) = find_ascii_ci(&body[pos..], "<parameter") else {
            break;
        };
        let start = pos + rel_start;
        let after_name = start + "<parameter".len();
        let bytes = body.as_bytes();
        if after_name >= bytes.len() {
            break;
        }
        let next_b = bytes[after_name];
        if !next_b.is_ascii_whitespace() && next_b != b'>' {
            pos = after_name;
            continue;
        }
        let Some(gt_idx) = find_tag_close(body, after_name) else {
            break;
        };
        let open_tag = &body[start..=gt_idx];
        let val_start = gt_idx + 1;
        let Some(rel_close) = find_ascii_ci(&body[val_start..], "</parameter>") else {
            break;
        };
        let raw_val = &body[val_start..val_start + rel_close];
        pos = val_start + rel_close + "</parameter>".len();

        if let Some(param_name) = extract_xml_attr(open_tag, "name") {
            let trimmed_name = param_name.trim();
            if !trimmed_name.is_empty() {
                map.insert(trimmed_name.to_string(), parse_xml_param_value(raw_val));
            }
        }
    }

    Value::Object(map)
}

fn parse_xml_param_value(raw: &str) -> Value {
    let trimmed = raw.trim();
    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
        if !matches!(parsed, Value::String(_)) {
            return parsed;
        }
    }

    if raw.contains('\n') {
        let mut s = raw;
        if let Some(rest) = s.strip_prefix("\r\n") {
            s = rest;
        } else if let Some(rest) = s.strip_prefix('\n') {
            s = rest;
        }
        if let Some(rest) = s.strip_suffix("\r\n") {
            s = rest;
        } else if let Some(rest) = s.strip_suffix('\n') {
            s = rest;
        }
        Value::String(s.to_string())
    } else {
        Value::String(trimmed.to_string())
    }
}

/// Extract an attribute value like `name="Read"` or `name='Read'` from an XML tag.
fn extract_xml_attr(open_tag: &str, attr_lower: &str) -> Option<String> {
    let bytes = open_tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && !bytes[i].is_ascii_alphabetic() && bytes[i] != b'_' {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
        {
            i += 1;
        }
        let key_end = i;
        if key_end == key_start {
            break;
        }
        let key = &open_tag[key_start..key_end];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let val = &open_tag[val_start..i];
        i += 1;
        if key.eq_ignore_ascii_case(attr_lower) {
            return Some(val.to_string());
        }
    }
    None
}

/// Parse either a standard JSON object or a Gemma-style relaxed object
/// such as `{file_path:"a.rs",offset:1,flag:true}`.
fn parse_gemma_object(input: &str) -> Option<Value> {
    let cleaned = strip_control_tokens(input);
    let trimmed = cleaned.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if val.is_object() {
            return Some(val);
        }
    }

    let mut parser = GemmaParser::new(trimmed);
    let val = parser.parse_object(0)?;
    parser.skip_ws();
    if parser.pos == parser.src.len() {
        Some(val)
    } else {
        None
    }
}

struct GemmaParser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> GemmaParser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() && bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_PARSE_DEPTH {
            return None;
        }
        self.skip_ws();
        if self.peek_byte()? != b'{' {
            return None;
        }
        self.pos += 1;

        let mut map = Map::new();
        loop {
            self.skip_ws();
            if self.peek_byte()? == b'}' {
                self.pos += 1;
                return Some(Value::Object(map));
            }

            let key = self.parse_key()?;
            self.skip_ws();
            if self.peek_byte()? != b':' {
                return None;
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            map.insert(key, value);

            self.skip_ws();
            match self.peek_byte()? {
                b',' => {
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    return Some(Value::Object(map));
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_PARSE_DEPTH {
            return None;
        }
        self.skip_ws();
        if self.peek_byte()? != b'[' {
            return None;
        }
        self.pos += 1;

        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if self.peek_byte()? == b']' {
                self.pos += 1;
                return Some(Value::Array(items));
            }
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.peek_byte()? {
                b',' => {
                    self.pos += 1;
                }
                b']' => {
                    self.pos += 1;
                    return Some(Value::Array(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_key(&mut self) -> Option<String> {
        self.skip_ws();
        match self.peek_byte()? {
            b'"' | b'\'' => self.parse_quoted_string(),
            _ => {
                let start = self.pos;
                let bytes = self.src.as_bytes();
                while self.pos < bytes.len()
                    && (bytes[self.pos].is_ascii_alphanumeric()
                        || bytes[self.pos] == b'_'
                        || bytes[self.pos] == b'-')
                {
                    self.pos += 1;
                }
                if self.pos > start {
                    Some(self.src[start..self.pos].to_string())
                } else {
                    None
                }
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Option<Value> {
        self.skip_ws();
        match self.peek_byte()? {
            b'"' | b'\'' => self.parse_quoted_string().map(Value::String),
            b'{' => self.parse_object(depth),
            b'[' => self.parse_array(depth),
            _ => self.parse_scalar(),
        }
    }

    fn parse_quoted_string(&mut self) -> Option<String> {
        let quote = self.peek_byte()? as char;
        if quote != '"' && quote != '\'' {
            return None;
        }
        self.pos += 1;

        let mut out = String::new();
        while self.pos < self.src.len() {
            let ch = self.src[self.pos..].chars().next()?;
            self.pos += ch.len_utf8();
            if ch == '\\' {
                let esc = self.src[self.pos..].chars().next()?;
                self.pos += esc.len_utf8();
                match esc {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    '/' => out.push('/'),
                    other => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else if ch == quote {
                return Some(out);
            } else {
                out.push(ch);
            }
        }
        None
    }

    fn parse_scalar(&mut self) -> Option<Value> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() && !matches!(bytes[self.pos], b',' | b'}' | b']') {
            self.pos += 1;
        }
        let token = self.src[start..self.pos].trim();
        if token.is_empty() {
            return None;
        }
        if let Ok(v) = serde_json::from_str::<Value>(token) {
            return Some(v);
        }
        Some(Value::String(token.to_string()))
    }
}

fn canonicalize_tool_name(name: &str, known_tools: &[String]) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    known_tools
        .iter()
        .find(|t| t.eq_ignore_ascii_case(trimmed))
        .cloned()
}

fn next_tool_use_id() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("tag_call_{}", &raw[..12])
}

fn strip_control_tokens(input: &str) -> String {
    let mut out = input.to_string();
    for token in CONTROL_TOKENS {
        if out.contains(token) {
            out = out.replace(token, "");
        }
    }
    out
}

fn flush_text(buf: &mut String, blocks: &mut Vec<ContentBlock>) {
    if buf.is_empty() {
        return;
    }
    let cleaned = strip_control_tokens(buf).trim().to_string();
    buf.clear();
    if !cleaned.is_empty() {
        blocks.push(ContentBlock::Text { text: cleaned });
    }
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// ASCII case-insensitive substring search. Only pass pure ASCII needles so
/// returned byte indices are always valid UTF-8 character boundaries.
fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() {
        return Some(0);
    }
    if h.len() < n.len() {
        return None;
    }
    let limit = h.len() - n.len();
    (0..=limit).find(|&i| {
        h[i..i + n.len()]
            .iter()
            .zip(n.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<String> {
        vec![
            "Read".into(),
            "Write".into(),
            "Edit".into(),
            "Bash".into(),
            "Glob".into(),
        ]
    }

    #[test]
    fn parses_deepseek_think_and_qwen_tool_call() {
        let raw = r#"<think>Let me inspect Cargo.toml first.</think>
I'll read the file.
<tool_call>{"name": "Read", "arguments": {"file_path": "Cargo.toml", "offset": 1}}</tool_call>"#;

        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 3);

        match &blocks[0] {
            ContentBlock::Thinking { thinking, .. } => {
                assert_eq!(thinking, "Let me inspect Cargo.toml first.");
            }
            other => panic!("expected Thinking, got {other:?}"),
        }
        match &blocks[1] {
            ContentBlock::Text { text } => assert_eq!(text, "I'll read the file."),
            other => panic!("expected Text, got {other:?}"),
        }
        match &blocks[2] {
            ContentBlock::ToolUse { id, name, input } => {
                assert!(id.starts_with("tag_call_"));
                assert_eq!(name, "Read");
                assert_eq!(input, &json!({"file_path": "Cargo.toml", "offset": 1}));
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }
    }

    #[test]
    fn parses_gemma_thought_and_call_syntax() {
        let raw = r#"<thought>Need to check a.rs with offset 1.</thought>
call:read{file_path:"a.rs",offset:1,verbose:true}"#;

        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 2);

        match &blocks[0] {
            ContentBlock::Thinking { thinking, .. } => {
                assert_eq!(thinking, "Need to check a.rs with offset 1.");
            }
            other => panic!("expected Thinking, got {other:?}"),
        }
        match &blocks[1] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Read");
                assert_eq!(
                    input,
                    &json!({"file_path": "a.rs", "offset": 1, "verbose": true})
                );
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }
    }

    #[test]
    fn parses_gemma_call_with_json_object_and_nested_values() {
        let raw = r#"call:Bash{"command": "echo \"hi\"", "timeout_ms": 5000}"#;
        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Bash");
                assert_eq!(
                    input,
                    &json!({"command": "echo \"hi\"", "timeout_ms": 5000})
                );
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }
    }

    #[test]
    fn parses_reasoning_tag_and_function_call_input_parameters_and_stringified_args() {
        let raw = r#"<reasoning>Checking alternatives.</reasoning>
<function_call>{"name": "read", "input": {"file_path": "lib.rs"}}</function_call>
<tool_call>{"name": "GLOB", "parameters": "{\"pattern\": \"**/*.rs\"}"}</tool_call>"#;

        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 3);
        assert!(matches!(
            &blocks[0],
            ContentBlock::Thinking { thinking, .. } if thinking == "Checking alternatives."
        ));
        assert!(matches!(
            &blocks[1],
            ContentBlock::ToolUse { name, input, .. }
            if name == "Read" && input == &json!({"file_path": "lib.rs"})
        ));
        assert!(matches!(
            &blocks[2],
            ContentBlock::ToolUse { name, input, .. }
            if name == "Glob" && input == &json!({"pattern": "**/*.rs"})
        ));
    }

    #[test]
    fn parses_xml_invoke_standalone_and_wrapped() {
        let raw = r#"<function_calls>
<invoke name="Read">
  <parameter name="file_path">a.rs</parameter>
  <parameter name="offset">10</parameter>
</invoke>
</function_calls>
<tool_call>
<invoke name="Write">
  <parameter name="file_path">b.rs</parameter>
  <parameter name="content">
fn main() {
    println!("hi");
}
</parameter>
</invoke>
</tool_call>
<invoke name="bash"><parameter name="command">ls -la</parameter></invoke>"#;

        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 3);
        match &blocks[0] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Read");
                assert_eq!(input, &json!({"file_path": "a.rs", "offset": 10}));
            }
            other => panic!("expected Read, got {other:?}"),
        }
        match &blocks[1] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Write");
                assert_eq!(
                    input,
                    &json!({"file_path": "b.rs", "content": "fn main() {\n    println!(\"hi\");\n}"})
                );
            }
            other => panic!("expected Write, got {other:?}"),
        }
        match &blocks[2] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Bash");
                assert_eq!(input, &json!({"command": "ls -la"}));
            }
            other => panic!("expected Bash, got {other:?}"),
        }
    }

    #[test]
    fn parses_fenced_tool_call_block() {
        let raw = "Sure:\n```tool_call\n{\"name\":\"Read\",\"arguments\":{\"file_path\":\"src/main.rs\"}}\n```\nDone.";
        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 3);
        assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == "Sure:"));
        assert!(matches!(
            &blocks[1],
            ContentBlock::ToolUse { name, input, .. }
            if name == "Read" && input == &json!({"file_path": "src/main.rs"})
        ));
        assert!(matches!(&blocks[2], ContentBlock::Text { text } if text == "Done."));
    }

    #[test]
    fn ignores_unknown_tool_names_and_preserves_as_text() {
        let raw = r#"Docs example: <tool_call>{"name": "FakeTool", "arguments": {"x": 1}}</tool_call>
And call:UnknownTool{x:1}
And <invoke name="Imaginary"><parameter name="a">b</parameter></invoke>
And ```tool_call
{"name": "NoSuchTool", "arguments": {}}
```"#;

        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            ContentBlock::Text { text } => {
                assert!(text.contains("FakeTool"));
                assert!(text.contains("UnknownTool"));
                assert!(text.contains("Imaginary"));
                assert!(text.contains("NoSuchTool"));
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[test]
    fn handles_unclosed_tags_and_malformed_json_without_panicking() {
        let unclosed_think = "<think>Still thinking about UTF-8: äöü 🚀";
        let blocks = parse_raw_assistant_text(unclosed_think, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(
            &blocks[0],
            ContentBlock::Thinking { thinking, .. } if thinking == "Still thinking about UTF-8: äöü 🚀"
        ));

        let unclosed_tool =
            r#"Before <tool_call>{"name": "Read", "arguments": {"file_path": "a.rs""#;
        let blocks = parse_raw_assistant_text(unclosed_tool, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(
            matches!(&blocks[0], ContentBlock::Text { text } if text.starts_with("Before <tool_call>"))
        );

        let malformed = r#"<tool_call>{not valid json}</tool_call>"#;
        let blocks = parse_raw_assistant_text(malformed, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == malformed));

        let unclosed_gemma = r#"call:Read{file_path:"a.rs""#;
        let blocks = parse_raw_assistant_text(unclosed_gemma, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == unclosed_gemma));

        let unclosed_fence = "```tool_call\n{\"name\":\"Read\",\"arguments\":{}";
        let blocks = parse_raw_assistant_text(unclosed_fence, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == unclosed_fence));

        let unclosed_invoke = r#"<invoke name="Read"><parameter name="file_path">a.rs"#;
        let blocks = parse_raw_assistant_text(unclosed_invoke, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == unclosed_invoke));
    }

    #[test]
    fn strips_special_control_tokens() {
        let raw = "<start_of_turn>model\n<think>plan<|eot_id|></think>Hello<|im_end|><|im_start|><|end_of_text|><end_of_turn>model<end_of_turn>";
        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 3);
        assert!(matches!(
            &blocks[0],
            ContentBlock::Text { text } if text == "model"
        ));
        assert!(matches!(
            &blocks[1],
            ContentBlock::Thinking { thinking, .. } if thinking == "plan"
        ));
        assert!(matches!(
            &blocks[2],
            ContentBlock::Text { text } if text == "Hello"
        ));
    }

    #[test]
    fn normalize_preserves_native_tool_use_and_still_extracts_thinking() {
        let input = vec![
            ContentBlock::Text {
                text: r#"<think>native call ready</think>Hi<|im_end|><tool_call>{"name":"Read","arguments":{"file_path":"dup.rs"}}</tool_call>"#.into(),
            },
            ContentBlock::ToolUse {
                id: "call_native_1".into(),
                name: "Read".into(),
                input: json!({"file_path": "real.rs"}),
            },
        ];

        let out = normalize_response_blocks(input, &tools());
        assert_eq!(out.len(), 3);
        assert!(matches!(
            &out[0],
            ContentBlock::Thinking { thinking, .. } if thinking == "native call ready"
        ));
        assert!(matches!(
            &out[1],
            ContentBlock::Text { text } if text.starts_with("Hi<tool_call>")
        ));
        assert!(matches!(
            &out[2],
            ContentBlock::ToolUse { id, name, input }
            if id == "call_native_1" && name == "Read" && input == &json!({"file_path": "real.rs"})
        ));
    }

    #[test]
    fn normalize_extracts_tagged_tool_calls_when_no_native_tool_use() {
        let input = vec![ContentBlock::Text {
            text: r#"<thought>ok</thought><tool_call>{"name":"Read","arguments":{"file_path":"a.rs"}}</tool_call><|im_end|>"#.into(),
        }];
        let out = normalize_response_blocks(input, &tools());
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0], ContentBlock::Thinking { thinking, .. } if thinking == "ok"));
        assert!(matches!(&out[1], ContentBlock::ToolUse { name, .. } if name == "Read"));
    }

    #[test]
    fn needs_text_tool_prompt_matches_local_open_weight_models() {
        assert!(needs_text_tool_prompt(
            "huggingface",
            "google/gemma-3-27b-it"
        ));
        assert!(needs_text_tool_prompt("ollama", "qwen3-coder:30b"));
        assert!(needs_text_tool_prompt("lmstudio", "my-custom-model"));
        assert!(needs_text_tool_prompt("local", "deepseek-r1:14b"));
        assert!(needs_text_tool_prompt("vllm", "meta-llama/Llama-3.3-70B"));
        assert!(needs_text_tool_prompt("custom", "mistral-small"));
        assert!(needs_text_tool_prompt("openai_compat", "phi-4"));
        assert!(needs_text_tool_prompt("openai_compat", "nous-hermes-3"));
        assert!(needs_text_tool_prompt("openai", "hf:gemma-3"));

        assert!(!needs_text_tool_prompt("anthropic", "claude-sonnet-4-5"));
        assert!(!needs_text_tool_prompt("openai", "gpt-4o"));
        assert!(!needs_text_tool_prompt("gemini", "gemini-2.5-pro"));
        assert!(!needs_text_tool_prompt("deepseek", "deepseek-chat"));
        assert!(!needs_text_tool_prompt("openrouter", "qwen/qwen3-coder"));
        assert!(!needs_text_tool_prompt(
            "local",
            "some-proprietary-tool-model"
        ));
    }

    #[test]
    fn build_text_tool_instructions_renders_compact_schemas() {
        assert_eq!(build_text_tool_instructions(&[]), "");

        let defs = vec![
            json!({
                "name": "Read",
                "description": "Read a file\nfrom disk.",
                "input_schema": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" }
                    },
                    "required": ["file_path"]
                }
            }),
            json!({
                "name": "Glob",
                "parameters": {
                    "type": "object",
                    "properties": { "pattern": { "type": "string" } }
                }
            }),
        ];

        let prompt = build_text_tool_instructions(&defs);
        assert!(prompt.contains("<tool_call>"));
        assert!(prompt.contains("Read: Read a file from disk."));
        assert!(prompt.contains("\"file_path\":{\"type\":\"string\"}"));
        assert!(prompt.contains("- Glob\n  parameters:"));
        assert!(prompt.contains("\"pattern\":{\"type\":\"string\"}"));
    }

    #[test]
    fn call_prefix_inside_word_or_url_is_ignored() {
        let raw = r#"See recall:Read{file_path:"a.rs"} and http://call:Read{file_path:"a.rs"}"#;
        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], ContentBlock::Text { .. }));
    }

    #[test]
    fn glm_arg_key_value_and_zero_arg_calls_parse() {
        let raw = "<tool_call>\nRead\n<arg_key>file_path</arg_key><arg_value>src/main.rs</arg_value>\n<arg_key>offset</arg_key><arg_value>10</arg_value>\n</tool_call>";
        let blocks = parse_raw_assistant_text(raw, &tools());
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "Read");
                assert_eq!(input["file_path"], "src/main.rs");
                assert_eq!(input["offset"], 10);
            }
            other => panic!("expected ToolUse, got {other:?}"),
        }

        let zero_arg = "<tool_call>Read</tool_call>";
        let zblocks = parse_raw_assistant_text(zero_arg, &tools());
        assert_eq!(zblocks.len(), 1);
        assert!(
            matches!(&zblocks[0], ContentBlock::ToolUse { name, input, .. } if name == "Read" && input == &json!({}))
        );

        let unknown =
            "<tool_call>UnknownTool<arg_key>a</arg_key><arg_value>b</arg_value></tool_call>";
        let ublocks = parse_raw_assistant_text(unknown, &tools());
        assert!(matches!(&ublocks[0], ContentBlock::Text { .. }));
    }
}
