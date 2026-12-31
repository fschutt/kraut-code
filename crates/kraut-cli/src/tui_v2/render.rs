use crate::tui_v2::modals::render_modal;
use crate::tui_v2::theme::Theme;
use crate::tui_v2::view_model::{
    DiffLine, DiffLineKind, EffortLevelView, PermissionModeView, ScreenPhase, ToolRunStatus,
    TranscriptEntry, TuiState,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Top-level render entry point for the Kraut Code v2 TUI.
pub fn render_app(frame: &mut Frame, state: &mut TuiState) {
    let area = frame.area();
    let theme = state.theme();

    // Paint background cleanly for themes that specify an explicit canvas bg (e.g. Light/Nord/Dracula/Monokai/Solarized).
    if theme.bg != ratatui::style::Color::Reset {
        frame.render_widget(Block::default().style(Style::default().bg(theme.bg)), area);
    }

    match state.phase {
        ScreenPhase::TrustDialog => render_trust_dialog(frame, area, state, &theme),
        ScreenPhase::Main => render_main_screen(frame, area, state, &theme),
    }
}

/// Renders the initial "Trust this folder?" screen matching Claude Code v2.1.358.
pub fn render_trust_dialog(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let rule_line = "─".repeat(area.width as usize);
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(14);

    // Full-width horizontal rule at top
    lines.push(Line::from(Span::styled(
        rule_line,
        Style::default().fg(theme.rule),
    )));
    lines.push(Line::from(""));

    // Title
    lines.push(Line::from(Span::styled(
        " Trust this folder?",
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    // Folder path
    lines.push(Line::from(Span::styled(
        format!(" {}", state.trust.folder_path),
        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    // Description & Learn more URL
    lines.push(Line::from(Span::styled(
        " Files here can run code without asking.",
        Style::default().fg(theme.fg),
    )));
    lines.push(Line::from(vec![
        Span::styled(" Learn more: ", Style::default().fg(theme.fg_muted)),
        Span::styled(
            state.trust.learn_more_url.clone(),
            Style::default()
                .fg(theme.info)
                .add_modifier(Modifier::UNDERLINED),
        ),
    ]));
    lines.push(Line::from(""));

    // Choice 0: No, exit (safe default)
    let no_selected = state.trust.selected == 0;
    lines.push(choice_line("No, exit", no_selected, theme));

    // Choice 1: Yes, I trust this folder
    let yes_selected = state.trust.selected == 1;
    lines.push(choice_line("Yes, I trust this folder", yes_selected, theme));

    lines.push(Line::from(""));

    // Footer hint
    lines.push(Line::from(Span::styled(
        " enter to confirm · esc to cancel",
        Style::default().fg(theme.fg_dim),
    )));

    let paragraph = Paragraph::new(lines)
        .style(Style::default().bg(theme.bg).fg(theme.fg))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn choice_line(label: &str, selected: bool, theme: &Theme) -> Line<'static> {
    if selected {
        Line::from(vec![
            Span::styled(
                " ❯ ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                label.to_string(),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from(vec![
            Span::raw("   "),
            Span::styled(label.to_string(), Style::default().fg(theme.fg)),
        ])
    }
}

/// Renders the clean, spacious main interactive screen matching Claude Code v2.1.358.
pub fn render_main_screen(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    if area.width < 10 || area.height < 6 {
        return;
    }

    // Dynamic header height: 1 line in focus mode, 10 lines when Our Lady Braille portrait fits
    // (9 lines + 1 spacer), or 4 lines on compact terminals.
    let header_height: u16 = if state.config.focus_mode {
        1
    } else if area.height >= 22 {
        10
    } else {
        4
    };

    // Dynamic prompt height: 1..=6 lines based on actual input newlines / wrapping.
    let inner_input_w = area.width.saturating_sub(3) as usize; // "❯ " + 1 margin
    let prompt_content_lines = compute_wrapped_input_lines(&state.input, inner_input_w.max(1));
    let prompt_lines = prompt_content_lines.clamp(1, 6) as u16;

    // Layout: Header | Conversation | Status Hint (◉ xhigh · /effort) | Top Rule | Prompt | Bottom Rule | Footer Mode
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(prompt_lines),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    let header_area = chunks[0];
    let convo_area = chunks[1];
    let hint_area = chunks[2];
    let top_rule_area = chunks[3];
    let prompt_area = chunks[4];
    let bottom_rule_area = chunks[5];
    let footer_area = chunks[6];

    // 1. Top header block (clean open canvas, NO box borders)
    render_header(frame, header_area, state, theme);

    // 2. Scrollable conversation area
    render_transcript(frame, convo_area, state, theme);

    // 3. Status hint row (`◉ xhigh · /effort` right-aligned)
    render_hint_row(frame, hint_area, state, theme);

    // 4. Horizontal rule borders above and below prompt
    let full_rule = "─".repeat(area.width as usize);
    let rule_style = Style::default().fg(theme.rule);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(full_rule.clone(), rule_style))),
        top_rule_area,
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(full_rule, rule_style))),
        bottom_rule_area,
    );

    // 5. Prompt input (`❯ ...`)
    let cursor_xy = render_prompt_input(frame, prompt_area, state, theme);

    // 6. Footer permission mode line (`⏵⏵ bypass permissions on (shift+tab to cycle)`)
    render_footer(frame, footer_area, state, theme);

    // 7. Floating `/` slash autocomplete popup anchored right above the hint/prompt rule
    if state.is_slash_popup_open() {
        render_slash_popup(frame, convo_area, hint_area, state, theme);
    }

    // 8. Active modal or floating overlay (including BtwOverlay)
    if let Some(modal) = state.active_modal.clone() {
        let modal_cursor = render_modal(frame, area, convo_area, hint_area, state, &modal, theme);
        if let Some((x, y)) = modal_cursor {
            frame.set_cursor_position((x, y));
        }
    } else if let Some((x, y)) = cursor_xy {
        frame.set_cursor_position((x, y));
    }
}

const OURLADY_MASCOT: &str = include_str!("../../../../art/ourlady-12.txt");

fn render_header(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    let marian_blue = match theme.id {
        crate::tui_v2::theme::ThemeId::Ansi => ratatui::style::Color::Blue,
        crate::tui_v2::theme::ThemeId::Light => ratatui::style::Color::Rgb(32, 98, 204),
        _ => ratatui::style::Color::Rgb(96, 168, 252),
    };
    let art_style = Style::default().fg(marian_blue);

    if state.config.focus_mode {
        let line = Line::from(vec![
            Span::styled(" ✝ ", art_style.add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{} v{}", state.app_name, state.app_version),
                Style::default()
                    .fg(theme.fg_muted)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {} · {} · focus", state.model_name, state.provider_name),
                Style::default().fg(theme.fg_dim),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let meta_lines = [
        vec![
            Span::styled(
                state.app_name.clone(),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" v{}", state.app_version),
                Style::default().fg(theme.fg_muted),
            ),
        ],
        vec![
            Span::styled(
                state.model_name.clone(),
                Style::default().fg(theme.fg_muted),
            ),
            Span::styled(" with ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                format!("{} effort", state.effort),
                Style::default().fg(effort_color(state.effort, theme)),
            ),
            Span::styled(" · ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                state.provider_name.clone(),
                Style::default().fg(theme.fg_muted),
            ),
        ],
        vec![Span::styled(
            state.cwd_display.clone(),
            Style::default().fg(theme.fg_dim),
        )],
    ];

    // Full Our Lady Braille mascot (from deskewed art/ourlady-12.txt) when vertical space allows.
    if area.height >= 10 {
        let mut lines: Vec<Line<'static>> = Vec::with_capacity(10);
        for (idx, art_row) in OURLADY_MASCOT.lines().take(9).enumerate() {
            let mut spans = vec![
                Span::raw("  "),
                Span::styled(art_row.to_string(), art_style),
                Span::raw("   "),
            ];
            if (2..=4).contains(&idx) {
                spans.extend(meta_lines[idx - 2].iter().cloned());
            }
            lines.push(Line::from(spans));
        }
        lines.push(Line::from(""));
        frame.render_widget(Paragraph::new(lines), area);
        return;
    }

    // Compact fallback for short terminals (<22 rows).
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(4);
    for (idx, row) in meta_lines.into_iter().enumerate() {
        let badge = if idx == 0 { "  ✝  " } else { "     " };
        let mut spans = vec![Span::styled(badge, art_style.add_modifier(Modifier::BOLD))];
        spans.extend(row);
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    frame.render_widget(Paragraph::new(lines), area);
}

fn render_transcript(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let max_width = area.width.saturating_sub(4) as usize;

    for entry in &state.entries {
        match entry {
            TranscriptEntry::User(text) => {
                let text_lines: Vec<&str> = text.split('\n').collect();
                for (i, line) in text_lines.iter().enumerate() {
                    if i == 0 {
                        lines.push(Line::from(vec![
                            Span::styled(
                                "❯ ",
                                Style::default()
                                    .fg(theme.user_prompt)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                (*line).to_string(),
                                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                            ),
                        ]));
                    } else {
                        lines.push(Line::from(vec![
                            Span::raw("  "),
                            Span::styled((*line).to_string(), Style::default().fg(theme.fg)),
                        ]));
                    }
                }
                lines.push(Line::from(""));
            }
            TranscriptEntry::Assistant(text) => {
                render_markdown_light(text, theme, &mut lines);
                lines.push(Line::from(""));
            }
            TranscriptEntry::Thinking { text, collapsed } => {
                if !state.config.show_thinking || *collapsed {
                    let preview_chars = text.chars().count();
                    lines.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            format!("∴ Thought ({preview_chars} chars)"),
                            Style::default()
                                .fg(theme.fg_dim)
                                .add_modifier(Modifier::ITALIC),
                        ),
                    ]));
                } else {
                    lines.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(
                            "∴ Thinking",
                            Style::default()
                                .fg(theme.fg_muted)
                                .add_modifier(Modifier::ITALIC),
                        ),
                    ]));
                    for l in text.lines() {
                        lines.push(Line::from(vec![
                            Span::raw("    "),
                            Span::styled(
                                l.to_string(),
                                Style::default()
                                    .fg(theme.fg_dim)
                                    .add_modifier(Modifier::ITALIC),
                            ),
                        ]));
                    }
                }
                lines.push(Line::from(""));
            }
            TranscriptEntry::Tool {
                name,
                summary,
                output,
                status,
                diff,
            } => {
                let (dot, dot_color) = match status {
                    ToolRunStatus::Running => {
                        let sp = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                        (sp, theme.accent)
                    }
                    ToolRunStatus::Done => ("●", theme.success),
                    ToolRunStatus::Error => ("●", theme.error),
                };

                let header = if summary.is_empty() {
                    name.clone()
                } else {
                    format!("{name}({summary})")
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("  {dot} "), Style::default().fg(dot_color)),
                    Span::styled(
                        header,
                        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                    ),
                ]));

                if let Some(out) = output {
                    let out_lines: Vec<&str> = out.lines().collect();
                    let show_count = if state.config.focus_mode { 2 } else { 6 };
                    for (i, ol) in out_lines.iter().take(show_count).enumerate() {
                        let prefix = if i == 0 { "  └ " } else { "    " };
                        let truncated = truncate_chars(ol, max_width.max(12));
                        let fg = if *status == ToolRunStatus::Error {
                            theme.error
                        } else {
                            theme.fg_muted
                        };
                        lines.push(Line::from(vec![
                            Span::styled(prefix, Style::default().fg(theme.fg_dim)),
                            Span::styled(truncated, Style::default().fg(fg)),
                        ]));
                    }
                    if out_lines.len() > show_count {
                        lines.push(Line::from(Span::styled(
                            format!("    … +{} more lines", out_lines.len() - show_count),
                            Style::default().fg(theme.fg_dim),
                        )));
                    }
                }

                if !diff.is_empty() && !state.config.focus_mode {
                    let max_diff = 14;
                    for dl in diff.iter().take(max_diff) {
                        lines.push(styled_diff_line(dl, theme, "    "));
                    }
                    if diff.len() > max_diff {
                        lines.push(Line::from(Span::styled(
                            format!(
                                "    … +{} more diff lines (/diff to view all)",
                                diff.len() - max_diff
                            ),
                            Style::default().fg(theme.fg_dim),
                        )));
                    }
                }

                lines.push(Line::from(""));
            }
            TranscriptEntry::System(text) => {
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        format!("· {text}"),
                        Style::default()
                            .fg(theme.fg_muted)
                            .add_modifier(Modifier::ITALIC),
                    ),
                ]));
                lines.push(Line::from(""));
            }
            TranscriptEntry::Error(text) => {
                for (i, l) in text.lines().enumerate() {
                    let prefix = if i == 0 { "  ✕ " } else { "    " };
                    lines.push(Line::from(vec![
                        Span::styled(prefix, Style::default().fg(theme.error)),
                        Span::styled(l.to_string(), Style::default().fg(theme.error)),
                    ]));
                }
                lines.push(Line::from(""));
            }
        }
    }

    if state.busy {
        let sp = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
        let label = state.status_message.as_deref().unwrap_or("Thinking…");
        lines.push(Line::from(vec![
            Span::styled(format!("  {sp} "), Style::default().fg(theme.accent)),
            Span::styled(
                label.to_string(),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::ITALIC),
            ),
            Span::styled("  (esc to interrupt)", Style::default().fg(theme.fg_dim)),
        ]));
    }

    // Estimate rendered wrapped line count for accurate scroll clamping.
    let viewport_h = area.height as usize;
    let wrap_w = area.width.max(1) as usize;
    let total_lines: usize = lines
        .iter()
        .map(|l| {
            let w = l.width();
            if w == 0 { 1 } else { w.div_ceil(wrap_w) }
        })
        .sum();

    state.total_rendered_lines = total_lines;
    state.last_viewport_height = viewport_h;

    let max_scroll = total_lines.saturating_sub(viewport_h);
    if state.auto_scroll {
        state.scroll = max_scroll;
    } else {
        state.scroll = state.scroll.min(max_scroll);
        if state.scroll == max_scroll {
            state.auto_scroll = true;
        }
    }

    let scroll_y = state.scroll.min(u16::MAX as usize) as u16;
    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y, 0));
    frame.render_widget(paragraph, area);
}

pub(crate) fn render_markdown_light(text: &str, theme: &Theme, out: &mut Vec<Line<'static>>) {
    let mut in_code_block = false;
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            let lang = trimmed.trim_start_matches('`').trim();
            if in_code_block && !lang.is_empty() {
                out.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(format!("┌ {lang}"), Style::default().fg(theme.fg_dim)),
                ]));
            } else {
                let marker = if in_code_block { "┌" } else { "└" };
                out.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(marker, Style::default().fg(theme.fg_dim)),
                ]));
            }
            continue;
        }

        if in_code_block {
            out.push(Line::from(vec![
                Span::styled("  │ ", Style::default().fg(theme.fg_dim)),
                Span::styled(
                    raw_line.to_string(),
                    Style::default().fg(theme.code_fg).bg(theme.code_bg),
                ),
            ]));
            continue;
        }

        // Heading detection
        if trimmed.starts_with('#') {
            let level_stripped = trimmed.trim_start_matches('#').trim_start();
            out.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    level_stripped.to_string(),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
            continue;
        }

        let mut spans: Vec<Span<'static>> = vec![Span::raw("  ")];
        let content = if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            spans.push(Span::styled(
                "• ",
                Style::default().fg(theme.accent_secondary),
            ));
            rest
        } else {
            raw_line
        };
        parse_inline_markdown(content, theme, &mut spans);
        out.push(Line::from(spans));
    }

    // Preserve empty assistant message space while streaming begins
    if text.is_empty() {
        out.push(Line::from("  "));
    }
}

fn parse_inline_markdown(line: &str, theme: &Theme, spans: &mut Vec<Span<'static>>) {
    let mut buf = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;

    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };

    let base_style = Style::default().fg(theme.fg);

    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|c| *c == '`') {
                flush(&mut buf, spans, base_style);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                spans.push(Span::styled(
                    code,
                    Style::default().fg(theme.code_fg).bg(theme.code_bg),
                ));
                i = i + 2 + end;
                continue;
            }
        }
        // Bold: **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(rel) = find_double_star(&chars[i + 2..]) {
                flush(&mut buf, spans, base_style);
                let bold: String = chars[i + 2..i + 2 + rel].iter().collect();
                spans.push(Span::styled(bold, base_style.add_modifier(Modifier::BOLD)));
                i = i + 4 + rel;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }

    flush(&mut buf, spans, base_style);
}

fn find_double_star(chars: &[char]) -> Option<usize> {
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '*' && chars[i + 1] == '*' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Renders the right-aligned `◉ <effort> · /effort` status hint row directly above the prompt bar.
fn render_hint_row(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    let w = area.width as usize;

    // Left subtle status badges
    let mut left_spans: Vec<Span<'static>> = Vec::new();
    let mut left_len = 0usize;

    if !state.auto_scroll {
        let s = "  ↓ scrolled up · End to jump";
        left_len += s.chars().count();
        left_spans.push(Span::styled(s, Style::default().fg(theme.warning)));
    } else if state.config.fast_mode {
        let s = "  ⚡ fast";
        left_len += s.chars().count();
        left_spans.push(Span::styled(s, Style::default().fg(theme.warning)));
    } else if let Some(msg) = &state.status_message {
        if !state.busy {
            let s = format!("  {}", truncate_chars(msg, w.saturating_sub(28)));
            left_len += s.chars().count();
            left_spans.push(Span::styled(s, Style::default().fg(theme.fg_dim)));
        }
    }

    // Right-aligned exact Claude Code v2.1.358 indicator: `◉ xhigh · /effort`
    let effort_str = state.effort.as_str();
    let right_text = format!("◉ {effort_str} · /effort ");
    let right_len = right_text.chars().count();

    let mut spans = left_spans;
    if left_len + right_len < w {
        let gap = w - left_len - right_len;
        spans.push(Span::raw(" ".repeat(gap)));
    } else if left_len > 0 {
        spans.push(Span::raw(" "));
    }

    spans.push(Span::styled(
        "◉ ",
        Style::default().fg(effort_color(state.effort, theme)),
    ));
    spans.push(Span::styled(
        effort_str.to_string(),
        Style::default().fg(theme.fg_muted),
    ));
    spans.push(Span::styled(
        " · /effort ",
        Style::default().fg(theme.fg_dim),
    ));

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_prompt_input(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let prompt_prefix = "❯ ";
    let prefix_w = 2u16;
    let avail_w = area.width.saturating_sub(prefix_w).max(1) as usize;

    let mut lines: Vec<Line<'static>> = Vec::new();
    let input_lines: Vec<&str> = if state.input.is_empty() {
        vec![""]
    } else {
        state.input.split('\n').collect()
    };

    for (idx, part) in input_lines.iter().enumerate() {
        let prefix = if idx == 0 {
            Span::styled(
                prompt_prefix,
                Style::default()
                    .fg(theme.user_prompt)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::raw("  ")
        };
        lines.push(Line::from(vec![
            prefix,
            Span::styled((*part).to_string(), Style::default().fg(theme.fg)),
        ]));
    }

    // Scroll vertically within prompt area if > 6 lines
    let before_cursor = &state.input[..state.cursor_pos.min(state.input.len())];
    let (cur_row, cur_col) = compute_cursor_row_col(before_cursor, avail_w);
    let visible_h = area.height as usize;
    let scroll_y = cur_row.saturating_sub(visible_h.saturating_sub(1));

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((scroll_y as u16, 0));
    frame.render_widget(paragraph, area);

    let screen_x =
        area.x + prefix_w + (cur_col as u16).min(area.width.saturating_sub(prefix_w + 1));
    let screen_y = area.y + (cur_row - scroll_y) as u16;
    if screen_y < area.y + area.height {
        Some((screen_x, screen_y))
    } else {
        None
    }
}

fn render_footer(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    let (icon, label) = state.mode.footer_label();
    let mode_color = mode_color(state.mode, theme);

    let left = format!("  {icon} {label} ");
    let cycle_hint = "(shift+tab to cycle)";

    let mut spans = vec![
        Span::styled(left.clone(), Style::default().fg(mode_color)),
        Span::styled(cycle_hint, Style::default().fg(theme.fg_dim)),
    ];

    // Subtle right-aligned usage info only on wider terminals when non-zero
    let left_len = left.chars().count() + cycle_hint.len();
    let right_text = if state.usage.cost_usd > 0.0 {
        format!(
            "${:.3} · {}% ctx  ",
            state.usage.cost_usd,
            state.usage.context_percent()
        )
    } else if state.usage.context_used > 0 {
        format!("{}% ctx  ", state.usage.context_percent())
    } else {
        String::new()
    };

    if !right_text.is_empty() && area.width as usize > left_len + right_text.len() + 4 {
        let gap = area.width as usize - left_len - right_text.len();
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(right_text, Style::default().fg(theme.fg_dim)));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Floating `/` autocomplete popup rendered directly above the prompt bar.
fn render_slash_popup(
    frame: &mut Frame,
    convo_area: Rect,
    hint_area: Rect,
    state: &TuiState,
    theme: &Theme,
) {
    let matches = state.filtered_slash_commands();
    if matches.is_empty() || convo_area.height < 3 {
        return;
    }

    let max_visible = 8.min(convo_area.height.saturating_sub(2) as usize).max(1);
    let total = matches.len();
    let selected = state.slash_selected.min(total - 1);
    let start = if selected >= max_visible {
        selected + 1 - max_visible
    } else {
        0
    };
    let shown = (total - start).min(max_visible);
    let popup_h = ((shown as u16) + 2).min(convo_area.height);
    let popup_w = hint_area
        .width
        .saturating_sub(2)
        .min(100)
        .max(hint_area.width.min(24));
    let x = hint_area
        .x
        .saturating_add(1)
        .min(hint_area.x + hint_area.width.saturating_sub(popup_w));
    let y = hint_area.y.saturating_sub(popup_h).max(convo_area.y);

    let popup_area = Rect::new(x, y, popup_w, popup_h);
    frame.render_widget(Clear, popup_area);

    let title = if total > max_visible {
        format!(" Commands ({}/{}) ", selected + 1, total)
    } else {
        " Commands ".to_string()
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.modal_border))
        .style(Style::default().bg(theme.modal_bg))
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.fg_muted)
                .add_modifier(Modifier::BOLD),
        ));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(shown);
    let inner_w = inner.width as usize;

    for (offset, item) in matches.iter().skip(start).take(shown).enumerate() {
        let is_sel = start + offset == selected;
        let row_bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };

        let cmd_col = if item.args.is_empty() {
            item.command.clone()
        } else {
            format!("{} {}", item.command, item.args)
        };
        let cmd_width = 28.min(inner_w / 2).max(inner_w.min(12));
        let cmd_display = pad_or_truncate(&cmd_col, cmd_width);
        let desc_max = inner_w.saturating_sub(cmd_width + 4);
        let desc_display = truncate_chars(&item.description, desc_max);

        let prefix = if is_sel { " ❯ " } else { "   " };
        let cmd_fg = if is_sel { theme.accent } else { theme.fg };
        let desc_fg = if is_sel {
            theme.selection_fg
        } else {
            theme.fg_muted
        };

        let mut pad_tail = String::new();
        let used = 3 + cmd_display.chars().count() + 1 + desc_display.chars().count();
        if used < inner_w {
            pad_tail = " ".repeat(inner_w - used);
        }

        lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(theme.accent).bg(row_bg)),
            Span::styled(
                cmd_display,
                Style::default()
                    .fg(cmd_fg)
                    .bg(row_bg)
                    .add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(" ", Style::default().bg(row_bg)),
            Span::styled(desc_display, Style::default().fg(desc_fg).bg(row_bg)),
            Span::styled(pad_tail, Style::default().bg(row_bg)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

pub fn styled_diff_line(dl: &DiffLine, theme: &Theme, indent: &str) -> Line<'static> {
    let style = match dl.kind {
        DiffLineKind::FileHeader => Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        DiffLineKind::HunkHeader => Style::default().fg(theme.diff_hunk_fg),
        DiffLineKind::Added => Style::default().fg(theme.diff_add_fg).bg(theme.diff_add_bg),
        DiffLineKind::Removed => Style::default().fg(theme.diff_del_fg).bg(theme.diff_del_bg),
        DiffLineKind::Context => Style::default().fg(theme.fg_muted),
    };
    Line::from(vec![
        Span::raw(indent.to_string()),
        Span::styled(dl.text.clone(), style),
    ])
}

pub fn effort_color(effort: EffortLevelView, theme: &Theme) -> ratatui::style::Color {
    match effort {
        EffortLevelView::Low => theme.effort_low,
        EffortLevelView::Medium => theme.effort_medium,
        EffortLevelView::High => theme.effort_high,
        EffortLevelView::XHigh => theme.effort_xhigh,
        EffortLevelView::Max => theme.effort_max,
    }
}

pub fn mode_color(mode: PermissionModeView, theme: &Theme) -> ratatui::style::Color {
    match mode {
        PermissionModeView::Manual => theme.mode_manual,
        PermissionModeView::AcceptEdits => theme.mode_accept_edits,
        PermissionModeView::Auto => theme.mode_auto,
        PermissionModeView::Plan => theme.mode_plan,
        PermissionModeView::DontAsk => theme.mode_dont_ask,
        PermissionModeView::BypassPermissions => theme.mode_bypass,
    }
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

pub fn pad_or_truncate(s: &str, width: usize) -> String {
    let t = truncate_chars(s, width);
    let len = t.chars().count();
    if len < width {
        format!("{t}{}", " ".repeat(width - len))
    } else {
        t
    }
}

fn compute_wrapped_input_lines(input: &str, width: usize) -> usize {
    if input.is_empty() {
        return 1;
    }
    let w = width.max(1);
    input
        .split('\n')
        .map(|line| {
            let len = line.chars().count();
            if len == 0 { 1 } else { len.div_ceil(w) }
        })
        .sum()
}

fn compute_cursor_row_col(before_cursor: &str, width: usize) -> (usize, usize) {
    let w = width.max(1);
    let mut row = 0usize;
    let mut col = 0usize;
    for ch in before_cursor.chars() {
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += 1;
            if col >= w {
                row += 1;
                col = 0;
            }
        }
    }
    (row, col)
}
