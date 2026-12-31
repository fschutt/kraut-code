//! Deterministic JSON UI-script replay & truecolor SVG snapshot renderer.
//!
//! Inspired by Azul's `e2e/` JSON fixtures (`{"op": "mount", ...}`), this lets you
//! dependency-inject any TUI state, open any modal, simulate keystrokes/resizes,
//! and render the real `ratatui` `TestBackend` frame to plain text or crisp SVG.

use crate::tui_v2::input::handle_key_event;
use crate::tui_v2::render::render_app;
use crate::tui_v2::view_model::{
    ActiveModal, ApiErrorKind, ArchiveRow, ContextStatItem, ContextStatKind, DiffLine,
    EffortLevelView, HelpTab, ItemStatus, KeyValueItem, PermissionModeView, SessionItem,
    ToolRunStatus, TranscriptEntry, TuiState,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use serde_json::Value;
use std::path::Path;

pub struct ScriptOutput {
    pub snapshots_written: Vec<String>,
    pub last_text: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub last_svg: String,
}

/// Run a JSON UI script file and write any requested `snapshot` SVG/TXT outputs.
pub fn run_ui_script_file(path: &Path) -> Result<ScriptOutput, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read UI script {}: {e}", path.display()))?;
    run_ui_script_json(&raw)
}

/// Execute a JSON UI script string (`{"setup": ..., "steps": [...]}`).
pub fn run_ui_script_json(raw: &str) -> Result<ScriptOutput, String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid UI script JSON: {e}"))?;
    let mut width = root
        .pointer("/setup/width")
        .and_then(Value::as_u64)
        .unwrap_or(100)
        .clamp(40, 220) as u16;
    let mut height = root
        .pointer("/setup/height")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(12, 80) as u16;

    let mut state = TuiState::new(
        "/Users/demo/kraut-code",
        "~/Development/kraut-code",
        "claude-haiku-4-5",
        "Anthropic",
        false,
    );
    let mut snapshots_written = Vec::new();
    let mut last_text = String::new();
    let mut last_svg = String::new();

    if let Some(steps) = root.get("steps").and_then(Value::as_array) {
        for step in steps {
            let op = step.get("op").and_then(Value::as_str).unwrap_or("");
            match op {
                "mount" => {
                    if let Some(w) = step.get("width").and_then(Value::as_u64) {
                        width = w.clamp(40, 220) as u16;
                    }
                    if let Some(h) = step.get("height").and_then(Value::as_u64) {
                        height = h.clamp(12, 80) as u16;
                    }
                    let cwd = step
                        .get("cwd")
                        .and_then(Value::as_str)
                        .unwrap_or("~/Development/kraut-code");
                    let model = step
                        .get("model")
                        .and_then(Value::as_str)
                        .unwrap_or("claude-haiku-4-5");
                    let provider = step
                        .get("provider")
                        .and_then(Value::as_str)
                        .unwrap_or("Anthropic");
                    let trust = step
                        .get("trust_dialog")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    state = TuiState::new(cwd, cwd, model, provider, trust);
                    if let Some(eff) = step.get("effort").and_then(Value::as_str)
                        && let Ok(parsed) = eff.parse::<EffortLevelView>()
                    {
                        state.effort = parsed;
                    }
                    if let Some(mode) = step.get("mode").and_then(Value::as_str)
                        && let Ok(parsed) = mode.parse::<PermissionModeView>()
                    {
                        state.mode = parsed;
                    }
                    if let Some(input) = step.get("input").and_then(Value::as_str) {
                        state.set_input(input.to_string());
                    }
                    if let Some(entries) = step.get("entries").and_then(Value::as_array) {
                        for e in entries {
                            append_entry_from_json(&mut state, e);
                        }
                    }
                }
                "append" => {
                    append_entry_from_json(&mut state, step);
                }
                "modal" => {
                    apply_modal_from_json(&mut state, step);
                }
                "resize" => {
                    if let Some(w) = step.get("width").and_then(Value::as_u64) {
                        width = w.clamp(40, 220) as u16;
                    }
                    if let Some(h) = step.get("height").and_then(Value::as_u64) {
                        height = h.clamp(12, 80) as u16;
                    }
                }
                "key" => {
                    let ctrl = step.get("ctrl").and_then(Value::as_bool).unwrap_or(false);
                    let mods = if ctrl {
                        KeyModifiers::CONTROL
                    } else {
                        KeyModifiers::NONE
                    };
                    let code = match step.get("code").and_then(Value::as_str).unwrap_or("") {
                        "enter" => KeyCode::Enter,
                        "esc" => KeyCode::Esc,
                        "up" => KeyCode::Up,
                        "down" => KeyCode::Down,
                        "tab" => KeyCode::Tab,
                        "space" => KeyCode::Char(' '),
                        "char" => {
                            let ch = step
                                .get("char")
                                .and_then(Value::as_str)
                                .and_then(|s| s.chars().next())
                                .unwrap_or(' ');
                            KeyCode::Char(ch)
                        }
                        _ => continue,
                    };
                    let _ = handle_key_event(&mut state, KeyEvent::new(code, mods));
                }
                "snapshot" => {
                    let (txt, svg) = render_state_snapshot(&mut state, width, height)?;
                    last_text = txt;
                    last_svg = svg;
                    if let Some(svg_path) = step.get("svg").and_then(Value::as_str) {
                        let p = Path::new(svg_path);
                        if let Some(parent) = p.parent()
                            && !parent.as_os_str().is_empty()
                        {
                            std::fs::create_dir_all(parent)
                                .map_err(|e| format!("create_dir_all failed: {e}"))?;
                        }
                        std::fs::write(p, &last_svg)
                            .map_err(|e| format!("failed writing {svg_path}: {e}"))?;
                        snapshots_written.push(svg_path.to_string());
                    }
                    if let Some(txt_path) = step.get("txt").and_then(Value::as_str) {
                        let p = Path::new(txt_path);
                        if let Some(parent) = p.parent()
                            && !parent.as_os_str().is_empty()
                        {
                            std::fs::create_dir_all(parent)
                                .map_err(|e| format!("create_dir_all failed: {e}"))?;
                        }
                        std::fs::write(p, &last_text)
                            .map_err(|e| format!("failed writing {txt_path}: {e}"))?;
                        snapshots_written.push(txt_path.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    if last_text.is_empty() {
        let (txt, svg) = render_state_snapshot(&mut state, width, height)?;
        last_text = txt;
        last_svg = svg;
    }

    Ok(ScriptOutput {
        snapshots_written,
        last_text,
        last_svg,
    })
}

fn append_entry_from_json(state: &mut TuiState, val: &Value) {
    let role = val.get("role").and_then(Value::as_str).unwrap_or("system");
    let text = val.get("text").and_then(Value::as_str).unwrap_or("");
    match role {
        "user" => state.entries.push(TranscriptEntry::User(text.to_string())),
        "assistant" => state
            .entries
            .push(TranscriptEntry::Assistant(text.to_string())),
        "error" => state.entries.push(TranscriptEntry::Error(text.to_string())),
        "tool" => {
            let name = val.get("name").and_then(Value::as_str).unwrap_or("Tool");
            let summary = val.get("summary").and_then(Value::as_str).unwrap_or("");
            let output = val
                .get("output")
                .and_then(Value::as_str)
                .map(str::to_string);
            let diff = val
                .get("diff")
                .and_then(Value::as_str)
                .map(DiffLine::parse_unified)
                .unwrap_or_default();
            state.entries.push(TranscriptEntry::Tool {
                name: name.to_string(),
                summary: summary.to_string(),
                output,
                status: ToolRunStatus::Done,
                diff,
            });
        }
        _ => state
            .entries
            .push(TranscriptEntry::System(text.to_string())),
    }
}

fn apply_modal_from_json(state: &mut TuiState, val: &Value) {
    match val.get("kind").and_then(Value::as_str).unwrap_or("") {
        "none" => state.active_modal = None,
        "search" => {
            state.active_modal = Some(ActiveModal::SearchPaymentsModal {
                provider: val
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("brave")
                    .to_string(),
                brave_key_status: val
                    .get("brave_key_status")
                    .and_then(Value::as_str)
                    .unwrap_or("keyring (BSA…9f2a)")
                    .to_string(),
                x402_enabled: val
                    .get("x402_enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                cdp_url: "http://127.0.0.1:9222".into(),
                rag_adapter_count: 0,
                selected: 0,
            });
        }
        "kev" => {
            state.active_modal = Some(ActiveModal::KevOptInModal {
                selected: 0,
                status: None,
            });
        }
        "archive" => {
            state.active_modal = Some(ActiveModal::ArchiveModal {
                rows: vec![
                    ArchiveRow {
                        id: "56f6b4e4".into(),
                        source_label: "claude".into(),
                        title: "UI redesign + base64 screenshots".into(),
                        modified_date: "2026-10-12".into(),
                        size_bytes: 184_000_000,
                        size_label: "175.5 MB".into(),
                        pct_share: 68,
                        selected_for_archive: true,
                    },
                    ArchiveRow {
                        id: "91ac2201".into(),
                        source_label: "antigravity".into(),
                        title: "Auth refactor & sandbox".into(),
                        modified_date: "2026-11-03".into(),
                        size_bytes: 62_000_000,
                        size_label: "59.1 MB".into(),
                        pct_share: 23,
                        selected_for_archive: false,
                    },
                    ArchiveRow {
                        id: "04fe9912".into(),
                        source_label: "gemini".into(),
                        title: "Quick regex helper".into(),
                        modified_date: "2026-12-20".into(),
                        size_bytes: 24_000_000,
                        size_label: "22.9 MB".into(),
                        pct_share: 9,
                        selected_for_archive: false,
                    },
                ],
                selected: 0,
                scroll: 0,
                date_from: String::new(),
                date_to: String::new(),
                editing_date: None,
                progress: None,
                status: None,
            });
        }
        "btw" => {
            state.active_modal = Some(ActiveModal::BtwOverlay {
                question: val
                    .get("question")
                    .and_then(Value::as_str)
                    .unwrap_or("Does sandbox-exec block reading ~/.ssh?")
                    .to_string(),
                answer: val
                    .get("answer")
                    .and_then(Value::as_str)
                    .unwrap_or("Yes — Seatbelt denies file-read* on ~/.ssh, ~/.aws, ~/.gnupg, and ~/.kraut/key-index.json.")
                    .to_string(),
                streaming: false,
                submitted: true,
            });
        }
        "context" => {
            state.context_stats = vec![
                ContextStatItem {
                    label: "System Prompt".into(),
                    tokens: 1_175,
                    kind: ContextStatKind::System,
                },
                ContextStatItem {
                    label: "Context Files".into(),
                    tokens: 820,
                    kind: ContextStatKind::ContextFiles,
                },
                ContextStatItem {
                    label: "Messages".into(),
                    tokens: 4_300,
                    kind: ContextStatKind::Messages,
                },
                ContextStatItem {
                    label: "Free".into(),
                    tokens: 193_705,
                    kind: ContextStatKind::Free,
                },
            ];
            state.active_modal = Some(ActiveModal::ContextModal { scroll: 0 });
        }
        "model" => {
            state.active_modal = Some(ActiveModal::ModelPicker {
                filter: String::new(),
                selected: 0,
                scroll: 0,
            });
        }
        "keys" => {
            state.active_modal = Some(ActiveModal::ListInspectorModal {
                title: "API Key Vault".into(),
                subtitle: Some("OS keyring · prefix auto-detect · stale alerts".into()),
                items: vec![
                    KeyValueItem::new("keyring:anthropic [default]", "sk-ant-…4QAA · active")
                        .with_status(ItemStatus::Ok),
                    KeyValueItem::new("keyring:venice [web3]", "vn_sk_…81bc · active")
                        .with_status(ItemStatus::Ok),
                    KeyValueItem::new("env:BRAVE_API_KEY", "BSA…9f2a · unimported")
                        .with_status(ItemStatus::Warning),
                ],
                filter: String::new(),
                selected: 0,
                scroll: 0,
            });
        }
        "api_error" => {
            state.active_modal = Some(ActiveModal::ApiErrorModal {
                kind: ApiErrorKind::Auth,
                provider: "anthropic".into(),
                message: "HTTP 401: Invalid API key — paste a new token to store in OS keyring."
                    .into(),
                warnings: vec!["1 loose plaintext key file detected on disk".into()],
                selected: 0,
                key_input: String::new(),
                entering_key: false,
            });
        }
        "resume" => {
            state.sessions = vec![SessionItem {
                id: "56f6b4e4-9d70-4787-b385-b4c16d997325".into(),
                title: "auth-refactor".into(),
                preview: "Add Seatbelt sandboxing & Kev routing".into(),
                message_count: 14,
                updated_at: "2026-12-31 01:02".into(),
                cwd: "~/Development/kraut-code".into(),
                model: Some("haiku".into()),
            }];
            state.active_modal = Some(ActiveModal::ResumePicker {
                filter: String::new(),
                selected: 0,
                scroll: 0,
            });
        }
        "help" => {
            state.active_modal = Some(ActiveModal::HelpModal {
                tab: HelpTab::SlashCommands,
                scroll: 0,
            });
        }
        "usage" => {
            use kraut_core::{ModelUsageTotals, UsageSummary};
            state.usage_summary = UsageSummary {
                total_turns: 42,
                unique_sessions: 7,
                total_input_tokens: 412_000,
                total_output_tokens: 89_500,
                total_cache_read_tokens: 210_000,
                total_cache_write_tokens: 48_000,
                total_cost_usd: 4.8250,
                today_cost_usd: 0.6420,
                today_tokens: 112_000,
                last_7d_cost_usd: 2.3810,
                last_7d_tokens: 390_000,
                this_month_cost_usd: 4.8250,
                this_month_tokens: 759_500,
                by_provider: vec![
                    ModelUsageTotals {
                        provider: "anthropic".into(),
                        model: String::new(),
                        turns: 18,
                        input_tokens: 190_000,
                        output_tokens: 42_000,
                        cache_read_tokens: 180_000,
                        cache_write_tokens: 48_000,
                        cost_usd: 2.9400,
                    },
                    ModelUsageTotals {
                        provider: "openai".into(),
                        model: String::new(),
                        turns: 10,
                        input_tokens: 102_000,
                        output_tokens: 21_500,
                        cache_read_tokens: 30_000,
                        cache_write_tokens: 0,
                        cost_usd: 1.1850,
                    },
                    ModelUsageTotals {
                        provider: "google".into(),
                        model: String::new(),
                        turns: 8,
                        input_tokens: 78_000,
                        output_tokens: 16_000,
                        cache_read_tokens: 0,
                        cache_write_tokens: 0,
                        cost_usd: 0.4200,
                    },
                    ModelUsageTotals {
                        provider: "openrouter".into(),
                        model: String::new(),
                        turns: 6,
                        input_tokens: 42_000,
                        output_tokens: 10_000,
                        cache_read_tokens: 0,
                        cache_write_tokens: 0,
                        cost_usd: 0.2800,
                    },
                ],
                by_model: vec![
                    ModelUsageTotals {
                        provider: "anthropic".into(),
                        model: "claude-sonnet-4-6".into(),
                        turns: 12,
                        input_tokens: 120_000,
                        output_tokens: 28_000,
                        cache_read_tokens: 160_000,
                        cache_write_tokens: 40_000,
                        cost_usd: 2.5200,
                    },
                    ModelUsageTotals {
                        provider: "openai".into(),
                        model: "gpt-5.4".into(),
                        turns: 10,
                        input_tokens: 102_000,
                        output_tokens: 21_500,
                        cache_read_tokens: 30_000,
                        cache_write_tokens: 0,
                        cost_usd: 1.1850,
                    },
                    ModelUsageTotals {
                        provider: "anthropic".into(),
                        model: "claude-haiku-4-5".into(),
                        turns: 6,
                        input_tokens: 70_000,
                        output_tokens: 14_000,
                        cache_read_tokens: 20_000,
                        cache_write_tokens: 8_000,
                        cost_usd: 0.4200,
                    },
                    ModelUsageTotals {
                        provider: "google".into(),
                        model: "gemini-2.5-pro".into(),
                        turns: 8,
                        input_tokens: 78_000,
                        output_tokens: 16_000,
                        cache_read_tokens: 0,
                        cache_write_tokens: 0,
                        cost_usd: 0.4200,
                    },
                ],
            };
            state.active_modal = Some(ActiveModal::UsageModal);
        }
        _ => {}
    }
}

pub fn render_state_snapshot(
    state: &mut TuiState,
    width: u16,
    height: u16,
) -> Result<(String, String), String> {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).map_err(|e| format!("terminal init failed: {e}"))?;
    terminal
        .draw(|f| render_app(f, state))
        .map_err(|e| format!("draw failed: {e}"))?;
    let buf = terminal.backend().buffer();
    Ok((buffer_to_text(buf), buffer_to_svg(buf)))
}

fn buffer_to_text(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            if let Some(cell) = buf.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn color_to_hex(c: Color, fallback: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Black => "#0f1410".into(),
        Color::Red => "#e06c75".into(),
        Color::Green => "#8de08b".into(),
        Color::Yellow => "#e5c07b".into(),
        Color::Blue => "#61afef".into(),
        Color::Magenta => "#c678dd".into(),
        Color::Cyan => "#56b6c2".into(),
        Color::Gray => "#abb2bf".into(),
        Color::DarkGray => "#5c6370".into(),
        Color::LightRed => "#ff7a85".into(),
        Color::LightGreen => "#a5f3a3".into(),
        Color::LightYellow => "#ffe08a".into(),
        Color::LightBlue => "#7cc4ff".into(),
        Color::LightMagenta => "#e099f5".into(),
        Color::LightCyan => "#7ae4f2".into(),
        Color::White => "#e8f1e9".into(),
        _ => fallback.into(),
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn buffer_to_svg(buf: &Buffer) -> String {
    let cw = 8.4_f32;
    let ch = 17.5_f32;
    let pad_x = 16.0_f32;
    let pad_y = 40.0_f32;
    let total_w = (buf.area.width as f32 * cw + pad_x * 2.0).ceil();
    let total_h = (buf.area.height as f32 * ch + pad_y + 18.0).ceil();

    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w}\" height=\"{total_h}\" viewBox=\"0 0 {total_w} {total_h}\">\n"
    ));
    svg.push_str(&format!(
        "<rect width=\"{total_w}\" height=\"{total_h}\" rx=\"12\" fill=\"#0f1410\" stroke=\"#2b3b2e\" stroke-width=\"1\"/>\n"
    ));
    svg.push_str("<circle cx=\"20\" cy=\"18\" r=\"5.5\" fill=\"#e06c75\"/>\n");
    svg.push_str("<circle cx=\"38\" cy=\"18\" r=\"5.5\" fill=\"#e5c07b\"/>\n");
    svg.push_str("<circle cx=\"56\" cy=\"18\" r=\"5.5\" fill=\"#8de08b\"/>\n");
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"22\" font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"12\" fill=\"#89a18d\" text-anchor=\"middle\">kraut — {}×{}</text>\n",
        total_w / 2.0,
        buf.area.width,
        buf.area.height
    ));

    for y in 0..buf.area.height {
        let py = pad_y + y as f32 * ch;
        for x in 0..buf.area.width {
            let Some(cell) = buf.cell((x, y)) else {
                continue;
            };
            let bg = color_to_hex(cell.bg, "#0f1410");
            if bg != "#0f1410" {
                let px = pad_x + x as f32 * cw;
                svg.push_str(&format!(
                    "<rect x=\"{px:.1}\" y=\"{py:.1}\" width=\"{cw:.1}\" height=\"{ch:.1}\" fill=\"{bg}\"/>\n"
                ));
            }
        }
        let mut run_start = 0u16;
        let mut run_text = String::new();
        let mut run_fg = String::new();
        for x in 0..=buf.area.width {
            let cell = if x < buf.area.width {
                buf.cell((x, y))
            } else {
                None
            };
            let (sym, fg) = match cell {
                Some(c) => (c.symbol(), color_to_hex(c.fg, "#e8f1e9")),
                None => ("", String::new()),
            };
            if x == buf.area.width || (sym != " " && !run_text.is_empty() && fg != run_fg) {
                if !run_text.trim().is_empty() {
                    let px = pad_x + run_start as f32 * cw;
                    let ty = py + 13.0;
                    svg.push_str(&format!(
                        "<text x=\"{px:.1}\" y=\"{ty:.1}\" xml:space=\"preserve\" font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"13.2\" fill=\"{run_fg}\">{}</text>\n",
                        escape_xml(&run_text)
                    ));
                }
                run_text.clear();
            }
            if let Some(c) = cell {
                let _ = c;
                if run_text.is_empty() {
                    run_start = x;
                    run_fg = fg;
                }
                run_text.push_str(sym);
            }
        }
    }

    svg.push_str("</svg>\n");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_mount_modal_and_snapshot_render_svg_and_text() {
        let script = r#"{
            "setup": { "width": 92, "height": 26 },
            "steps": [
                {
                    "op": "mount",
                    "model": "claude-haiku-4-5",
                    "provider": "Anthropic",
                    "entries": [
                        { "role": "user", "text": "Review sandbox.rs" },
                        { "role": "assistant", "text": "Seatbelt hides ~/.ssh and scrubs env vars." }
                    ]
                },
                { "op": "modal", "kind": "kev" },
                { "op": "snapshot" }
            ]
        }"#;
        let out = run_ui_script_json(script).unwrap();
        assert!(out.last_text.contains("Kev-0.6B"));
        assert!(out.last_svg.starts_with("<svg "));
        assert!(out.last_svg.contains("Kev-0.6B"));
        assert!(out.last_svg.contains("</svg>"));
    }
}
