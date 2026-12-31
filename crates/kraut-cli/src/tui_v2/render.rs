use crate::tui_v2::image_preview::{
    ImagePreviewCache, MAX_PREVIEW_IMAGES, PREVIEW_STRIP_HEIGHT, extract_png_attachments,
};
use crate::tui_v2::modals::{render_modal, render_pixel_grid_rows};
use crate::tui_v2::theme::Theme;
use crate::tui_v2::view_model::{
    ClickTarget, DiffLine, DiffLineKind, EffortLevelView, PermissionModeView,
    SANDBOX_CONFIG_ROW_COUNT, SANDBOX_ROW_CACHE_URL, SANDBOX_ROW_SECRETS_STORE, ScreenPhase,
    ToolRunStatus, TranscriptEntry, TuiState, sandbox_field_rows,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
    Wrap,
};

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const HEADER_OURLADY_GRID: &str = include_str!("../../../../art/ourlady-12.grid");

/// Top-level render entry point for the Kraut Code v2 TUI.
pub fn render_app(frame: &mut Frame, state: &mut TuiState) {
    render_app_with_images(frame, state, None);
}

/// Top-level render entry point with optional non-blocking PNG attachment previews.
pub fn render_app_with_images(
    frame: &mut Frame,
    state: &mut TuiState,
    images: Option<&mut ImagePreviewCache>,
) {
    let area = frame.area();
    let theme = state.theme().for_terminal();
    state.click_regions.clear();
    state.modal_rect = None;

    // Paint background cleanly for themes that specify an explicit canvas bg (e.g. Light/Nord/Dracula/Monokai/Solarized).
    if theme.bg != ratatui::style::Color::Reset {
        frame.render_widget(Block::default().style(Style::default().bg(theme.bg)), area);
    }

    match state.phase.clone() {
        ScreenPhase::TrustDialog => render_trust_dialog(frame, area, state, &theme),
        ScreenPhase::SandboxConfig {
            policy,
            selected,
            editing,
        } => render_sandbox_config(
            frame,
            area,
            &policy,
            selected,
            editing.as_ref().map(|(r, s)| (*r, s.as_str())),
            &state.detected_secrets_stores,
            state.status_message.as_deref(),
            &theme,
        ),
        ScreenPhase::Main => render_main_screen_with_images(frame, area, state, &theme, images),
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

/// Renders the startup sandbox configuration screen for `--safely-skip-permissions`.
#[allow(clippy::too_many_arguments)]
pub fn render_sandbox_config(
    frame: &mut Frame,
    area: Rect,
    policy: &kraut_core::SandboxPolicy,
    selected: usize,
    editing: Option<(usize, &str)>,
    detected_secrets_stores: &[String],
    status_message: Option<&str>,
    theme: &Theme,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let w = area.width as usize;
    let rule_line = "─".repeat(w);
    let mut header_lines: Vec<Line<'static>> = vec![
        Line::from(Span::styled(rule_line, Style::default().fg(theme.rule))),
        Line::from(Span::styled(
            " Sandbox Permissions (--safely-skip-permissions)",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            " Strict sandbox · CWD overlay · edit rules before starting",
            Style::default().fg(theme.fg_muted),
        )),
    ];

    let fields = sandbox_field_rows(policy);
    let mut rows: Vec<Line<'static>> = Vec::with_capacity(SANDBOX_CONFIG_ROW_COUNT + 1);
    let label_w = 24usize.min(w.saturating_sub(14));
    let val_max = w.saturating_sub(label_w + 8);

    for (idx, (label, val, is_toggle)) in fields.iter().enumerate() {
        let is_sel = idx == selected;
        let bg = if is_sel { theme.selection_bg } else { theme.bg };
        let marker = if is_sel { " ❯ " } else { "   " };
        let l_col = pad_or_truncate(label, label_w);
        let v_col = truncate_chars(val, val_max);
        let used = 3 + l_col.chars().count() + 2 + v_col.chars().count();
        let tail = " ".repeat(w.saturating_sub(used));
        let val_color = if *is_toggle && (val == "on" || val == "AnyPublic") {
            theme.success
        } else if val == "Off" || val == "off" {
            theme.warning
        } else {
            theme.fg
        };

        rows.push(Line::from(vec![
            Span::styled(
                marker,
                Style::default()
                    .fg(theme.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                l_col,
                Style::default()
                    .fg(if is_sel { theme.selection_fg } else { theme.fg })
                    .bg(bg)
                    .add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled("  ", Style::default().bg(bg)),
            Span::styled(v_col, Style::default().fg(val_color).bg(bg)),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
    }

    rows.push(Line::from(""));
    let start_sel = selected >= fields.len();
    let start_bg = if start_sel {
        theme.selection_bg
    } else {
        theme.bg
    };
    let start_label = "[ Start session with this policy ]";
    let start_used = 3 + start_label.chars().count();
    let start_tail = " ".repeat(w.saturating_sub(start_used));
    rows.push(Line::from(vec![
        Span::styled(
            if start_sel { " ❯ " } else { "   " },
            Style::default()
                .fg(theme.accent)
                .bg(start_bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            start_label,
            Style::default()
                .fg(if start_sel {
                    theme.accent
                } else {
                    theme.success
                })
                .bg(start_bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(start_tail, Style::default().bg(start_bg)),
    ]));

    let mut footer_lines: Vec<Line<'static>> = Vec::with_capacity(2);
    if let Some((row, buf)) = editing {
        let stores_hint;
        let hint = match row {
            1 | 2 => "off | anyPublic | host1, *.host2",
            7 => "cpu%, mem_mb, timeout_s (or none)",
            SANDBOX_ROW_SECRETS_STORE => {
                if detected_secrets_stores.is_empty() {
                    "off | store name"
                } else {
                    stores_hint = format!("off | detected: {}", detected_secrets_stores.join(", "));
                    stores_hint.as_str()
                }
            }
            SANDBOX_ROW_CACHE_URL => "off | https://cache.azlin.io | URL",
            _ => "comma-separated",
        };
        let label = fields.get(row).map(|(l, _, _)| *l).unwrap_or("value");
        footer_lines.push(Line::from(vec![
            Span::styled(
                format!(" Edit {label}: "),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(buf.to_string(), Style::default().fg(theme.fg)),
            Span::styled("█", Style::default().fg(theme.accent)),
            Span::styled(format!("  ({hint})"), Style::default().fg(theme.fg_dim)),
        ]));
        footer_lines.push(Line::from(Span::styled(
            " Enter save field · Esc cancel edit",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        if let Some(msg) = status_message {
            footer_lines.push(Line::from(Span::styled(
                format!(" {}", truncate_chars(msg, w.saturating_sub(2))),
                Style::default().fg(theme.warning),
            )));
        } else if selected == SANDBOX_ROW_SECRETS_STORE && !detected_secrets_stores.is_empty() {
            let hint = format!(
                " Detected secrets stores: {}",
                detected_secrets_stores.join(", ")
            );
            footer_lines.push(Line::from(Span::styled(
                truncate_chars(&hint, w.saturating_sub(1)),
                Style::default().fg(theme.fg_muted),
            )));
        }
        footer_lines.push(Line::from(Span::styled(
            " ↑/↓ select · Space/Enter toggle/edit · s start · Esc quit",
            Style::default().fg(theme.fg_dim),
        )));
    }

    let body_budget = (area.height as usize)
        .saturating_sub(header_lines.len() + footer_lines.len())
        .max(1);
    let sel_row = if start_sel {
        rows.len().saturating_sub(1)
    } else {
        selected.min(fields.len().saturating_sub(1))
    };
    let scroll = if rows.len() <= body_budget {
        0
    } else {
        sel_row
            .saturating_add(1)
            .saturating_sub(body_budget)
            .min(rows.len().saturating_sub(body_budget))
    };

    header_lines.extend(rows.into_iter().skip(scroll).take(body_budget));
    header_lines.extend(footer_lines);

    let paragraph = Paragraph::new(header_lines)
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
#[allow(dead_code)]
pub fn render_main_screen(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    render_main_screen_with_images(frame, area, state, theme, None);
}

fn render_main_screen_with_images(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    theme: &Theme,
    mut images: Option<&mut ImagePreviewCache>,
) {
    if area.width < 10 || area.height < 6 {
        return;
    }

    // Normal mode puts the 3-line welcome header at the top of the scrollable transcript
    // (matching Claude Code v2.1.358: visible when empty, scrolls away during coding so
    // every row goes to code/diffs). Focus mode keeps a compact 1-line pinned header
    // unless the terminal is very short, so the prompt box is always visible.
    let header_height: u16 = if state.config.focus_mode && area.height >= 10 {
        1
    } else {
        0
    };

    let cached_preview_paths: Vec<std::path::PathBuf> = if area.height >= 20 {
        if let Some(cache) = images.as_deref() {
            extract_png_attachments(&state.input)
                .into_iter()
                .filter(|p| cache.contains(p))
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let preview_height: u16 = if cached_preview_paths.is_empty() {
        0
    } else {
        PREVIEW_STRIP_HEIGHT
    };

    // Dynamic prompt height: 1..=6 lines, clamped so hint + rules + footer + >=1 convo row fit.
    let inner_input_w = area.width.saturating_sub(3) as usize; // "❯ " + 1 margin
    let prompt_content_lines = compute_wrapped_input_lines(&state.input, inner_input_w.max(1));
    let footer_height: u16 = if area.height >= 7 { 2 } else { 1 };
    let fixed_chrome = header_height
        .saturating_add(preview_height)
        .saturating_add(3)
        .saturating_add(footer_height); // hint + top rule + bottom rule + footer
    let max_prompt = area
        .height
        .saturating_sub(fixed_chrome.saturating_add(1))
        .clamp(1, 6);
    let prompt_lines = (prompt_content_lines as u16).clamp(1, max_prompt);

    // Layout: Header | Conversation | Preview Strip | Status Hint | Top Rule | Prompt | Bottom Rule | Footer
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Min(1),
            Constraint::Length(preview_height),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(prompt_lines),
            Constraint::Length(1),
            Constraint::Length(footer_height),
        ])
        .split(area);

    let header_area = chunks[0];
    let convo_area = chunks[1];
    let preview_area = chunks[2];
    let hint_area = chunks[3];
    let top_rule_area = chunks[4];
    let prompt_area = chunks[5];
    let bottom_rule_area = chunks[6];
    let footer_area = chunks[7];

    // 1. Top header block (only pinned in focus mode; normal mode scrolls with transcript)
    if header_height > 0 {
        render_header(frame, header_area, state, theme);
    }

    // 2. Scrollable conversation area
    render_transcript(frame, convo_area, state, theme);

    // 2b. Compact inline PNG attachment preview strip right above the hint row
    if preview_height > 0
        && let Some(cache) = images
    {
        let count = cached_preview_paths.len().min(MAX_PREVIEW_IMAGES);
        if count > 0 && preview_area.width > 0 && preview_area.height > 0 {
            let constraints = vec![Constraint::Ratio(1, count as u32); count];
            let slots = Layout::default()
                .direction(Direction::Horizontal)
                .constraints(constraints)
                .split(preview_area);
            for (path, slot) in cached_preview_paths
                .iter()
                .take(count)
                .zip(slots.iter().copied())
            {
                if slot.width > 0
                    && slot.height > 0
                    && let Some(protocol) = cache.get_mut(path)
                {
                    frame.render_stateful_widget(
                        ratatui_image::StatefulImage::default(),
                        slot,
                        protocol,
                    );
                }
            }
        }
    }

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
    render_prompt_input(frame, prompt_area, state, theme);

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
    }
}

fn welcome_header_lines(state: &TuiState, theme: &Theme) -> Vec<Line<'static>> {
    let pcolor = theme.provider_color(&state.provider_name);
    let info_rows: Vec<Vec<Span<'static>>> = vec![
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
            Span::styled(state.provider_name.clone(), Style::default().fg(pcolor)),
        ],
        vec![Span::styled(
            state.cwd_display.clone(),
            Style::default().fg(theme.fg_dim),
        )],
    ];

    if !state.show_mascot {
        let mut lines: Vec<Line<'static>> = info_rows
            .into_iter()
            .map(|row| {
                let mut spans = vec![Span::raw("  ")];
                spans.extend(row);
                Line::from(spans)
            })
            .collect();
        lines.push(Line::from(""));
        return lines;
    }

    let art_rows = render_pixel_grid_rows(HEADER_OURLADY_GRID, theme);
    let art_width = art_rows.first().map(Vec::len).unwrap_or(0);
    let info_offset = art_rows.len().saturating_sub(info_rows.len()) / 2;
    let total_rows = art_rows.len().max(info_rows.len());
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(total_rows + 1);
    for i in 0..total_rows {
        let mut spans = vec![Span::raw("  ")];
        if let Some(ar) = art_rows.get(i) {
            spans.extend(ar.iter().cloned());
        } else {
            spans.push(Span::raw(" ".repeat(art_width)));
        }
        if let Some(info_idx) = i.checked_sub(info_offset)
            && let Some(info) = info_rows.get(info_idx)
        {
            spans.push(Span::raw("  "));
            spans.extend(info.iter().cloned());
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines
}

fn render_header(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    if state.config.focus_mode {
        let line = Line::from(vec![
            Span::styled(
                format!(" {} v{}", state.app_name, state.app_version),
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

    frame.render_widget(Paragraph::new(welcome_header_lines(state, theme)), area);
}

fn render_transcript(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    state.tool_hitboxes.clear();

    let mut lines: Vec<Line<'static>> = if state.config.focus_mode {
        Vec::new()
    } else {
        welcome_header_lines(state, theme)
    };
    let wrap_w = area.width.max(1) as usize;
    let max_width = area.width.saturating_sub(4) as usize;
    let mut tool_ranges: Vec<(usize, usize, usize)> = Vec::new();
    let mut last_user_line: Option<(usize, String)> = None;

    for (entry_idx, entry) in state.entries.iter().enumerate() {
        match entry {
            TranscriptEntry::User(text) => {
                last_user_line = Some((
                    lines.len(),
                    sanitize_tui_line(text.lines().next().unwrap_or(text)),
                ));
                let text_lines: Vec<&str> = text.split('\n').collect();
                for (i, line) in text_lines.iter().enumerate() {
                    let cleaned = sanitize_tui_line(line);
                    let first_prefix = if i == 0 {
                        vec![Span::styled(
                            "❯ ",
                            Style::default()
                                .fg(theme.user_prompt)
                                .add_modifier(Modifier::BOLD),
                        )]
                    } else {
                        vec![Span::raw("  ")]
                    };
                    let style = if i == 0 {
                        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.fg)
                    };
                    let wrapped = wrap_styled_spans(
                        vec![Span::styled(cleaned, style)],
                        first_prefix,
                        vec![Span::raw("  ")],
                        wrap_w,
                    );
                    lines.extend(wrapped);
                }
                lines.push(Line::from(""));
            }
            TranscriptEntry::Assistant(text) => {
                render_markdown_wrapped(text, theme, wrap_w, &mut lines);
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
                    let style = Style::default()
                        .fg(theme.fg_dim)
                        .add_modifier(Modifier::ITALIC);
                    for l in text.lines() {
                        let cleaned = sanitize_tui_line(l);
                        let wrapped = wrap_styled_spans(
                            vec![Span::styled(cleaned, style)],
                            vec![Span::raw("    ")],
                            vec![Span::raw("    ")],
                            wrap_w,
                        );
                        lines.extend(wrapped);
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
                let start_line = lines.len();
                let expanded = state.is_tool_expanded(entry_idx);
                let (dot, dot_color) = match status {
                    ToolRunStatus::Running => {
                        let sp = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
                        (sp, theme.info)
                    }
                    ToolRunStatus::Done => ("●", theme.success),
                    ToolRunStatus::Error => ("●", theme.error),
                };

                let header = if summary.is_empty() {
                    sanitize_tui_line(name)
                } else {
                    format!(
                        "{}({})",
                        sanitize_tui_line(name),
                        sanitize_tui_line(summary)
                    )
                };
                let mut header_spans = vec![Span::styled(
                    header,
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                )];
                if expanded {
                    header_spans.push(Span::styled(
                        "  ▾ click or ctrl+t to collapse",
                        Style::default().fg(theme.fg_dim),
                    ));
                }
                let header_lines = wrap_styled_spans(
                    header_spans,
                    vec![Span::styled(
                        format!("  {dot} "),
                        Style::default().fg(dot_color),
                    )],
                    vec![Span::raw("    ")],
                    wrap_w,
                );
                lines.extend(header_lines);

                if let Some(out) = output {
                    let out_lines: Vec<&str> = out.lines().collect();
                    let show_count = if expanded {
                        80
                    } else if state.config.focus_mode {
                        2
                    } else {
                        4
                    };
                    let fg = if *status == ToolRunStatus::Error {
                        theme.error
                    } else {
                        theme.fg_muted
                    };
                    let out_style = Style::default().fg(fg);
                    for (i, ol) in out_lines.iter().take(show_count).enumerate() {
                        let prefix_str = if i == 0 { "  └ " } else { "    " };
                        let cleaned = sanitize_tui_line(ol);
                        if expanded {
                            let wrapped = hard_wrap_prefixed(
                                &cleaned,
                                out_style,
                                prefix_str,
                                "    ",
                                theme.fg_dim,
                                wrap_w,
                            );
                            lines.extend(wrapped);
                        } else {
                            let truncated = truncate_chars(&cleaned, max_width.max(12));
                            lines.push(Line::from(vec![
                                Span::styled(prefix_str, Style::default().fg(theme.fg_dim)),
                                Span::styled(truncated, out_style),
                            ]));
                        }
                    }
                    if out_lines.len() > show_count {
                        let remaining = out_lines.len() - show_count;
                        let hint = if expanded {
                            format!("    … +{remaining} more lines (click or ctrl+t to collapse)")
                        } else {
                            format!("    … +{remaining} more lines (click or ctrl+t to expand)")
                        };
                        lines.push(Line::from(Span::styled(
                            truncate_chars(&hint, wrap_w),
                            Style::default().fg(theme.fg_dim),
                        )));
                    }
                }

                if !diff.is_empty() && (!state.config.focus_mode || expanded) {
                    let max_diff = if expanded { 120 } else { 14 };
                    for dl in diff.iter().take(max_diff) {
                        lines.extend(styled_diff_lines_wrapped(dl, theme, "    ", wrap_w));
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

                let end_line = lines.len();
                tool_ranges.push((start_line, end_line, entry_idx));
                lines.push(Line::from(""));
            }
            TranscriptEntry::System(text) => {
                let cleaned = sanitize_tui_line(text);
                let style = Style::default()
                    .fg(theme.fg_muted)
                    .add_modifier(Modifier::ITALIC);
                lines.extend(wrap_styled_spans(
                    vec![Span::styled(cleaned, style)],
                    vec![Span::styled("  · ", style)],
                    vec![Span::raw("    ")],
                    wrap_w,
                ));
                lines.push(Line::from(""));
            }
            TranscriptEntry::Error(text) => {
                let style = Style::default().fg(theme.error);
                let is_paused_agent = text.starts_with("Agent \"") && text.contains("paused (");
                for (i, l) in text.lines().enumerate() {
                    let prefix = if i == 0 {
                        if is_paused_agent { "  ● " } else { "  ✕ " }
                    } else {
                        "    "
                    };
                    let cleaned = sanitize_tui_line(l);
                    lines.extend(wrap_styled_spans(
                        vec![Span::styled(cleaned, style)],
                        vec![Span::styled(prefix, style)],
                        vec![Span::raw("    ")],
                        wrap_w,
                    ));
                }
                lines.push(Line::from(""));
            }
        }
    }

    if state.busy {
        let sp = SPINNER_FRAMES[state.tick % SPINNER_FRAMES.len()];
        let label = state.status_message.as_deref().unwrap_or("Thinking…");
        lines.extend(wrap_styled_spans(
            vec![
                Span::styled(
                    label.to_string(),
                    Style::default()
                        .fg(theme.accent)
                        .add_modifier(Modifier::ITALIC),
                ),
                Span::styled("  (esc to interrupt)", Style::default().fg(theme.fg_dim)),
            ],
            vec![Span::styled(
                format!("  {sp} "),
                Style::default().fg(theme.accent),
            )],
            vec![Span::raw("    ")],
            wrap_w,
        ));
    }

    // All lines above are pre-wrapped to `wrap_w`, so `lines.len()` matches rendered rows exactly.
    let viewport_h = area.height as usize;
    let total_lines = lines.len();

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

    // Map tool entry line ranges to screen rows for mouse click-to-expand.
    let view_start = state.scroll;
    let view_end = view_start.saturating_add(viewport_h);
    for (start_line, end_line, entry_idx) in tool_ranges {
        if end_line > view_start && start_line < view_end {
            let y_start = area.y + start_line.saturating_sub(view_start) as u16;
            let y_end = area.y + (end_line.min(view_end) - view_start) as u16;
            if y_end > y_start {
                state.tool_hitboxes.push((y_start, y_end, entry_idx));
                state.push_click_region(
                    area.x,
                    y_start,
                    area.width,
                    y_end.saturating_sub(y_start),
                    ClickTarget::ToolEntry(entry_idx),
                );
            }
        }
    }

    let scroll_y = state.scroll.min(u16::MAX as usize) as u16;
    let paragraph = Paragraph::new(lines).scroll((scroll_y, 0));
    frame.render_widget(paragraph, area);

    // Sticky top user prompt bar when scrolled past the latest user prompt.
    let mut sb_top_offset = 0u16;
    if let Some((user_line_idx, prompt_preview)) = last_user_line
        && state.scroll > user_line_idx
        && area.height >= 4
        && !prompt_preview.trim().is_empty()
    {
        sb_top_offset = 1;
        let sticky_area = Rect::new(area.x, area.y, area.width, 1);
        let sticky_bg = theme.modal_bg;
        let max_preview = (area.width as usize).saturating_sub(4);
        let shown = truncate_chars(&prompt_preview, max_preview);
        let pad = " ".repeat((area.width as usize).saturating_sub(2 + shown.chars().count()));
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "❯ ",
                    Style::default()
                        .fg(theme.info)
                        .bg(sticky_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    shown,
                    Style::default()
                        .fg(theme.fg_muted)
                        .bg(sticky_bg)
                        .add_modifier(Modifier::DIM),
                ),
                Span::styled(pad, Style::default().bg(sticky_bg)),
            ])),
            sticky_area,
        );
    }

    if total_lines > viewport_h {
        let sb_area = Rect::new(
            area.x,
            area.y.saturating_add(sb_top_offset),
            area.width,
            area.height.saturating_sub(sb_top_offset),
        );
        let thumb_color = if !state.auto_scroll && state.scroll < max_scroll {
            theme.accent
        } else {
            theme.fg_dim
        };
        render_vertical_scrollbar_colored(
            frame,
            sb_area,
            total_lines,
            viewport_h,
            state.scroll,
            theme.rule,
            thumb_color,
        );
    }

    // Clickable `Jump to bottom (click) ↓` pill when scrolled up.
    if !state.auto_scroll && state.scroll < max_scroll && area.height >= 2 {
        let label = "  Jump to bottom (click) ↓  ";
        let pill_w = (label.chars().count() as u16).min(area.width);
        let pill_x = area.x + area.width.saturating_sub(pill_w) / 2;
        let pill_y = area.y + area.height.saturating_sub(1);
        let pill_area = Rect::new(pill_x, pill_y, pill_w, 1);
        let shown = truncate_chars(label, pill_w as usize);
        frame.render_widget(Clear, pill_area);
        let jump_hover = state.hovered_target == Some(ClickTarget::JumpToBottom);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                shown,
                Style::default()
                    .fg(if jump_hover {
                        theme.selection_fg
                    } else {
                        theme.info
                    })
                    .bg(theme.selection_bg)
                    .add_modifier(if jump_hover {
                        Modifier::BOLD | Modifier::UNDERLINED
                    } else {
                        Modifier::BOLD
                    }),
            ))),
            pill_area,
        );
        state.push_click_region(pill_x, pill_y, pill_w, 1, ClickTarget::JumpToBottom);
    }
}

/// Renders Markdown into pre-wrapped terminal lines with hanging-indent lists,
/// tight inter-bullet spacing, code fences, headings, blockquotes, tables, and
/// nested inline styles (`**bold**`, `*italic*`, `` `code` ``, `~~strike~~`, links).
pub(crate) fn render_markdown_wrapped(
    text: &str,
    theme: &Theme,
    max_width: usize,
    out: &mut Vec<Line<'static>>,
) {
    let raw_lines: Vec<String> = text.lines().map(sanitize_tui_line).collect();
    let mut in_code_block = false;
    let mut prev_was_blank = false;
    let mut emitted_assistant_dot = false;

    for (idx, raw_line) in raw_lines.iter().enumerate() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            prev_was_blank = false;
            let lang = trimmed.trim_start_matches('`').trim();
            if in_code_block && !lang.is_empty() {
                out.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("┌ ", Style::default().fg(theme.fg_dim)),
                    Span::styled(
                        lang.to_string(),
                        Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
                    ),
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
            let code_style = Style::default().fg(theme.code_fg).bg(theme.code_bg);
            out.extend(hard_wrap_prefixed(
                raw_line,
                code_style,
                "  │ ",
                "  │ ",
                theme.fg_dim,
                max_width,
            ));
            prev_was_blank = false;
            continue;
        }

        if trimmed.is_empty() {
            let prev_is_list = idx
                .checked_sub(1)
                .and_then(|p| raw_lines.get(p))
                .is_some_and(|l| is_markdown_list_item(l));
            let next_is_list = raw_lines[idx + 1..]
                .iter()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|l| is_markdown_list_item(l));
            // Collapse repeated blank lines and keep consecutive list items tight like Claude Code.
            if !prev_was_blank && !(prev_is_list && next_is_list) {
                out.push(Line::from(""));
                prev_was_blank = true;
            }
            continue;
        }
        prev_was_blank = false;

        // Horizontal rule: ---, ***, ___
        if is_horizontal_rule(trimmed) {
            let rule_w = if max_width > 4 {
                (max_width - 4).min(48)
            } else {
                12
            };
            out.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("─".repeat(rule_w), Style::default().fg(theme.rule)),
            ]));
            continue;
        }

        // Heading detection: #, ##, ###... (blue/cyan accent matching Claude Code)
        if let Some((level, heading_text)) = split_heading(trimmed) {
            let heading_color = match level {
                1 => theme.info,
                2 => theme.accent_secondary,
                _ => theme.info,
            };
            let style = Style::default()
                .fg(heading_color)
                .add_modifier(Modifier::BOLD);
            let spans = parse_inline_spans(heading_text, style, theme);
            out.extend(wrap_styled_spans(
                spans,
                vec![Span::raw("  ")],
                vec![Span::raw("  ")],
                max_width,
            ));
            continue;
        }

        // Blockquote: > ...
        if let Some(rest) = trimmed
            .strip_prefix("> ")
            .or_else(|| (trimmed == ">").then_some(""))
        {
            let quote_style = Style::default()
                .fg(theme.fg_muted)
                .add_modifier(Modifier::ITALIC);
            let spans = parse_inline_spans(rest, quote_style, theme);
            let bar = vec![Span::styled("  │ ", Style::default().fg(theme.fg_dim))];
            out.extend(wrap_styled_spans(spans, bar.clone(), bar, max_width));
            continue;
        }

        // GFM table separator / row
        if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 3 {
            if is_table_separator(trimmed) {
                let cells: Vec<usize> = trimmed[1..trimmed.len() - 1]
                    .split('|')
                    .map(|c| c.trim().len().max(3))
                    .collect();
                let sep = cells
                    .iter()
                    .map(|n| "─".repeat(*n + 2))
                    .collect::<Vec<_>>()
                    .join("┼");
                let line_str = format!("  ├{sep}┤");
                let shown = if max_width > 0 {
                    truncate_chars(&line_str, max_width)
                } else {
                    line_str
                };
                out.push(Line::from(Span::styled(
                    shown,
                    Style::default().fg(theme.rule),
                )));
                continue;
            }
            let base = Style::default().fg(theme.fg);
            let mut spans = vec![Span::styled("  │ ", Style::default().fg(theme.fg_dim))];
            let inner = &trimmed[1..trimmed.len() - 1];
            let cols: Vec<&str> = inner.split('|').collect();
            for (ci, col) in cols.iter().enumerate() {
                if ci > 0 {
                    spans.push(Span::styled(" │ ", Style::default().fg(theme.fg_dim)));
                }
                spans.extend(parse_inline_spans(col.trim(), base, theme));
            }
            spans.push(Span::styled(" │", Style::default().fg(theme.fg_dim)));
            out.push(Line::from(spans));
            continue;
        }

        let base_style = Style::default().fg(theme.fg);
        let leading_spaces = raw_line.len().saturating_sub(trimmed.len());
        let nest = (leading_spaces / 2).min(4);
        let indent = "  ".repeat(nest + 1);

        // Unordered bullet list: - / * / +
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let bullet = match nest {
                0 => "• ",
                1 => "◦ ",
                _ => "▪ ",
            };
            let first_prefix = vec![
                Span::raw(indent.clone()),
                Span::styled(bullet, Style::default().fg(theme.accent_secondary)),
            ];
            let cont_prefix = vec![Span::raw(format!("{indent}  "))];
            let spans = parse_inline_spans(rest, base_style, theme);
            out.extend(wrap_styled_spans(
                spans,
                first_prefix,
                cont_prefix,
                max_width,
            ));
            continue;
        }

        // Ordered list: 1. / 12. / 1)
        if let Some((marker, rest)) = split_ordered_list_prefix(trimmed) {
            let marker_text = format!("{marker} ");
            let cont_pad = " ".repeat(marker_text.chars().count());
            let first_prefix = vec![
                Span::raw(indent.clone()),
                Span::styled(
                    marker_text,
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
            ];
            let cont_prefix = vec![Span::raw(format!("{indent}{cont_pad}"))];
            let spans = parse_inline_spans(rest, base_style, theme);
            out.extend(wrap_styled_spans(
                spans,
                first_prefix,
                cont_prefix,
                max_width,
            ));
            continue;
        }

        // Regular paragraph line with `●` lead dot on first prose line & wrapped continuation.
        let spans = parse_inline_spans(raw_line, base_style, theme);
        let first_prefix = if !emitted_assistant_dot {
            emitted_assistant_dot = true;
            vec![Span::styled("● ", Style::default().fg(theme.fg))]
        } else {
            vec![Span::raw("  ")]
        };
        out.extend(wrap_styled_spans(
            spans,
            first_prefix,
            vec![Span::raw("  ")],
            max_width,
        ));
    }

    // Preserve empty assistant message space while streaming begins.
    if text.is_empty() {
        out.push(Line::from("  "));
    }
}

fn is_markdown_list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("+ ")
        || split_ordered_list_prefix(trimmed).is_some()
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let non_space: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    non_space.len() >= 3
        && non_space
            .first()
            .is_some_and(|ch| matches!(ch, '-' | '*' | '_') && non_space.iter().all(|c| c == ch))
}

fn is_table_separator(trimmed: &str) -> bool {
    let inner = &trimmed[1..trimmed.len().saturating_sub(1)];
    !inner.is_empty()
        && inner.contains('-')
        && inner
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_heading(trimmed: &str) -> Option<(usize, &str)> {
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if rest.is_empty() {
        return None;
    }
    rest.starts_with(' ').then_some((level, rest.trim_start()))
}

fn split_ordered_list_prefix(trimmed: &str) -> Option<(&str, &str)> {
    let digit_end = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_end == 0 || digit_end > 4 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let delim = *bytes.get(digit_end)?;
    if delim != b'.' && delim != b')' {
        return None;
    }
    if bytes.get(digit_end + 1) != Some(&b' ') {
        return None;
    }
    let marker = &trimmed[..=digit_end];
    let rest = trimmed[digit_end + 2..].trim_start();
    Some((marker, rest))
}

fn parse_inline_spans(line: &str, base_style: Style, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;

    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };

    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`'
            && let Some(end) = chars[i + 1..].iter().position(|c| *c == '`')
        {
            flush(&mut buf, &mut spans, base_style);
            let code: String = chars[i + 1..i + 1 + end].iter().collect();
            spans.push(Span::styled(
                code,
                Style::default().fg(theme.code_fg).bg(theme.code_bg),
            ));
            i = i + 2 + end;
            continue;
        }

        // Markdown link: [label](url)
        if chars[i] == '['
            && let Some(close_bracket) = chars[i + 1..].iter().position(|c| *c == ']')
        {
            let after_bracket = i + 1 + close_bracket + 1;
            if chars.get(after_bracket) == Some(&'(')
                && let Some(close_paren) = chars[after_bracket + 1..].iter().position(|c| *c == ')')
            {
                flush(&mut buf, &mut spans, base_style);
                let label: String = chars[i + 1..i + 1 + close_bracket].iter().collect();
                let url: String = chars[after_bracket + 1..after_bracket + 1 + close_paren]
                    .iter()
                    .collect();
                let shown = if label.is_empty() { url } else { label };
                spans.push(Span::styled(
                    shown,
                    Style::default()
                        .fg(theme.info)
                        .add_modifier(Modifier::UNDERLINED),
                ));
                i = after_bracket + 1 + close_paren + 1;
                continue;
            }
        }

        // Bold: **...** or __...__
        if i + 1 < chars.len()
            && ((chars[i] == '*' && chars[i + 1] == '*')
                || (chars[i] == '_' && chars[i + 1] == '_'))
        {
            let marker = chars[i];
            if let Some(rel) = find_double_char(&chars[i + 2..], marker)
                && rel > 0
            {
                flush(&mut buf, &mut spans, base_style);
                let inner: String = chars[i + 2..i + 2 + rel].iter().collect();
                let bold_style = base_style.add_modifier(Modifier::BOLD);
                spans.extend(parse_inline_spans(&inner, bold_style, theme));
                i = i + 4 + rel;
                continue;
            }
        }

        // Strikethrough: ~~...~~
        if i + 1 < chars.len()
            && chars[i] == '~'
            && chars[i + 1] == '~'
            && let Some(rel) = find_double_char(&chars[i + 2..], '~')
            && rel > 0
        {
            flush(&mut buf, &mut spans, base_style);
            let inner: String = chars[i + 2..i + 2 + rel].iter().collect();
            let strike_style = base_style.add_modifier(Modifier::CROSSED_OUT);
            spans.extend(parse_inline_spans(&inner, strike_style, theme));
            i = i + 4 + rel;
            continue;
        }

        // Italic: *...* or boundary-guarded _..._ (avoids italicizing snake_case_ids).
        if chars[i] == '*' || chars[i] == '_' {
            let marker = chars[i];
            let prev_is_alnum = i > 0 && chars[i - 1].is_alphanumeric();
            let next_is_nonspace = chars.get(i + 1).is_some_and(|c| !c.is_whitespace());
            if next_is_nonspace
                && (marker == '*' || !prev_is_alnum)
                && let Some(rel) = find_single_delim(&chars[i + 1..], marker)
                && rel > 0
            {
                flush(&mut buf, &mut spans, base_style);
                let inner: String = chars[i + 1..i + 1 + rel].iter().collect();
                let italic_style = base_style.add_modifier(Modifier::ITALIC);
                spans.extend(parse_inline_spans(&inner, italic_style, theme));
                i = i + 2 + rel;
                continue;
            }
        }

        buf.push(chars[i]);
        i += 1;
    }

    flush(&mut buf, &mut spans, base_style);
    spans
}

fn find_double_char(chars: &[char], target: char) -> Option<usize> {
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == target && chars[i + 1] == target {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_single_delim(chars: &[char], target: char) -> Option<usize> {
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == target {
            // Avoid matching inside ** or __ or whitespace before closing marker.
            let prev_ok = i > 0 && !chars[i - 1].is_whitespace();
            let after_ok = match target {
                '_' => chars.get(i + 1).is_none_or(|c| !c.is_alphanumeric()),
                _ => chars.get(i + 1) != Some(&target),
            };
            if prev_ok && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn spans_display_width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Word-wraps styled spans with distinct first-line and hanging-indent continuation prefixes.
/// When `max_width == 0`, emits a single unwrapped line.
fn wrap_styled_spans(
    spans: Vec<Span<'static>>,
    first_prefix: Vec<Span<'static>>,
    cont_prefix: Vec<Span<'static>>,
    max_width: usize,
) -> Vec<Line<'static>> {
    if max_width == 0 {
        let mut combined = first_prefix;
        combined.extend(spans);
        return vec![Line::from(combined)];
    }

    let first_w = spans_display_width(&first_prefix);
    let cont_w = spans_display_width(&cont_prefix);
    // Guard against absurdly narrow terminals so we always make forward progress.
    if first_w >= max_width || cont_w >= max_width {
        let mut combined = first_prefix;
        combined.extend(spans);
        return vec![Line::from(combined)];
    }

    // Tokenize into alternating whitespace runs and styled word runs so punctuation
    // glued to inline `code` or **bold** stays attached across line breaks.
    let mut tokens: Vec<(bool, Vec<(String, Style)>)> = Vec::new();
    for span in spans {
        let style = span.style;
        let text = span.content.into_owned();
        if text.is_empty() {
            continue;
        }
        let mut chunk = String::new();
        let mut chunk_is_ws: Option<bool> = None;
        for ch in text.chars() {
            let ws = ch.is_whitespace();
            if let Some(cur_ws) = chunk_is_ws
                && cur_ws != ws
            {
                append_token_piece(&mut tokens, cur_ws, std::mem::take(&mut chunk), style);
            }
            chunk_is_ws = Some(ws);
            chunk.push(ch);
        }
        if let Some(cur_ws) = chunk_is_ws
            && !chunk.is_empty()
        {
            append_token_piece(&mut tokens, cur_ws, chunk, style);
        }
    }

    let mut out: Vec<Line<'static>> = Vec::new();
    let mut cur_line: Vec<Span<'static>> = first_prefix;
    let mut cur_w = first_w;
    let mut line_has_content = false;
    let mut pending_ws: Vec<(String, Style)> = Vec::new();
    let mut pending_ws_w = 0usize;

    for (is_ws, pieces) in tokens {
        let tok_w: usize = pieces
            .iter()
            .map(|(s, _)| Span::raw(s.as_str()).width())
            .sum();
        if is_ws {
            if line_has_content {
                pending_ws_w += tok_w;
                pending_ws.extend(pieces);
            }
            continue;
        }

        if line_has_content && cur_w + pending_ws_w + tok_w <= max_width {
            for (s, st) in pending_ws.drain(..) {
                cur_w += Span::raw(s.as_str()).width();
                cur_line.push(Span::styled(s, st));
            }
            pending_ws_w = 0;
            for (s, st) in pieces {
                cur_w += Span::raw(s.as_str()).width();
                cur_line.push(Span::styled(s, st));
            }
            continue;
        }

        if line_has_content {
            out.push(Line::from(cur_line));
            cur_line = cont_prefix.clone();
            cur_w = cont_w;
            line_has_content = false;
            pending_ws.clear();
            pending_ws_w = 0;
        }

        // Now line is empty after its prefix; emit word, breaking across lines if wider than avail.
        if cur_w + tok_w <= max_width {
            for (s, st) in pieces {
                cur_w += Span::raw(s.as_str()).width();
                cur_line.push(Span::styled(s, st));
            }
            line_has_content = true;
        } else {
            let mut seg = String::new();
            for (s, st) in pieces {
                for ch in s.chars() {
                    let mut tmp = [0u8; 4];
                    let ch_str: &str = ch.encode_utf8(&mut tmp);
                    let cw = Span::raw(ch_str).width();
                    if line_has_content && cur_w + cw > max_width {
                        if !seg.is_empty() {
                            cur_line.push(Span::styled(std::mem::take(&mut seg), st));
                        }
                        out.push(Line::from(cur_line));
                        cur_line = cont_prefix.clone();
                        cur_w = cont_w;
                    }
                    seg.push(ch);
                    cur_w += cw;
                    line_has_content = true;
                }
                if !seg.is_empty() {
                    cur_line.push(Span::styled(std::mem::take(&mut seg), st));
                }
            }
        }
    }

    out.push(Line::from(cur_line));
    out
}

fn append_token_piece(
    tokens: &mut Vec<(bool, Vec<(String, Style)>)>,
    is_ws: bool,
    text: String,
    style: Style,
) {
    if let Some((last_ws, last_pieces)) = tokens.last_mut()
        && *last_ws == is_ws
    {
        last_pieces.push((text, style));
    } else {
        tokens.push((is_ws, vec![(text, style)]));
    }
}

/// Hard-wraps code/tool/diff lines while preserving exact leading whitespace and gutter prefix.
fn hard_wrap_prefixed(
    text: &str,
    style: Style,
    first_prefix: &str,
    cont_prefix: &str,
    prefix_fg: ratatui::style::Color,
    max_width: usize,
) -> Vec<Line<'static>> {
    let first_w = Span::raw(first_prefix).width();
    let cont_w = Span::raw(cont_prefix).width();
    if max_width == 0 || first_w >= max_width || cont_w >= max_width {
        return vec![Line::from(vec![
            Span::styled(first_prefix.to_string(), Style::default().fg(prefix_fg)),
            Span::styled(text.to_string(), style),
        ])];
    }

    let mut out = Vec::new();
    let mut cur_prefix = first_prefix;
    let mut cur_w = first_w;
    let mut seg = String::new();
    let mut tmp = [0u8; 4];

    for ch in text.chars() {
        let ch_str: &str = ch.encode_utf8(&mut tmp);
        let cw = Span::raw(ch_str).width();
        if !seg.is_empty() && cur_w + cw > max_width {
            out.push(Line::from(vec![
                Span::styled(cur_prefix.to_string(), Style::default().fg(prefix_fg)),
                Span::styled(std::mem::take(&mut seg), style),
            ]));
            cur_prefix = cont_prefix;
            cur_w = cont_w;
        }
        seg.push(ch);
        cur_w += cw;
    }

    out.push(Line::from(vec![
        Span::styled(cur_prefix.to_string(), Style::default().fg(prefix_fg)),
        Span::styled(seg, style),
    ]));
    out
}

fn styled_diff_lines_wrapped(
    dl: &DiffLine,
    theme: &Theme,
    indent: &str,
    max_width: usize,
) -> Vec<Line<'static>> {
    let style = match dl.kind {
        DiffLineKind::FileHeader => Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        DiffLineKind::HunkHeader => Style::default().fg(theme.diff_hunk_fg),
        DiffLineKind::Added => Style::default().fg(theme.diff_add_fg).bg(theme.diff_add_bg),
        DiffLineKind::Removed => Style::default().fg(theme.diff_del_fg).bg(theme.diff_del_bg),
        DiffLineKind::Context => Style::default().fg(theme.fg_muted),
    };
    let cleaned = sanitize_tui_line(&dl.text);
    hard_wrap_prefixed(&cleaned, style, indent, indent, theme.fg_dim, max_width)
}

/// Renders the right-aligned `◉ <effort> · /effort` status hint row directly above the prompt bar.
fn render_hint_row(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    let w = area.width as usize;

    // Left subtle status badges
    let mut left_spans: Vec<Span<'static>> = Vec::new();
    let mut left_len = 0usize;

    if !state.auto_scroll {
        let s = "  ↓ scrolled up · End to jump";
        left_len += s.chars().count();
        left_spans.push(Span::styled(s, Style::default().fg(theme.warning)));
    } else if state.tools_expanded {
        let s = "  ▾ tools expanded · ctrl+t";
        left_len += s.chars().count();
        left_spans.push(Span::styled(s, Style::default().fg(theme.fg_muted)));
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

    // Right-aligned indicator: optional clipboard hint + `◉ xhigh · /effort`
    let effort_str = state.effort.as_str();
    let effort_text = format!("◉ {effort_str} · /effort ");
    let effort_len = effort_text.chars().count();
    let clip_hint = "Image in clipboard · ctrl+v to paste  ·  ";
    let show_clip =
        state.clipboard_has_image && w > left_len + clip_hint.chars().count() + effort_len + 2;
    let right_len = effort_len
        + if show_clip {
            clip_hint.chars().count()
        } else {
            0
        };

    let mut spans = left_spans;
    if left_len + right_len < w {
        let gap = w - left_len - right_len;
        spans.push(Span::raw(" ".repeat(gap)));
    } else if left_len > 0 {
        spans.push(Span::raw(" "));
    }

    if show_clip {
        spans.push(Span::styled(clip_hint, Style::default().fg(theme.fg_dim)));
    }

    let effort_hover = state.hovered_target == Some(ClickTarget::EffortHint);
    let effort_x = area.x + area.width.saturating_sub(effort_len as u16);
    spans.push(Span::styled(
        "◉ ",
        Style::default().fg(effort_color(state.effort, theme)),
    ));
    spans.push(Span::styled(
        effort_str.to_string(),
        Style::default()
            .fg(if effort_hover {
                theme.fg
            } else {
                theme.fg_muted
            })
            .add_modifier(if effort_hover {
                Modifier::UNDERLINED
            } else {
                Modifier::empty()
            }),
    ));
    spans.push(Span::styled(
        " · /effort ",
        Style::default()
            .fg(if effort_hover {
                theme.fg_muted
            } else {
                theme.fg_dim
            })
            .add_modifier(if effort_hover {
                Modifier::UNDERLINED
            } else {
                Modifier::empty()
            }),
    ));

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
    state.push_click_region(
        effort_x,
        area.y,
        (effort_len as u16).min(area.width),
        1,
        ClickTarget::EffortHint,
    );
}

fn input_selection_style(theme: &Theme) -> Style {
    use crate::tui_v2::theme::{ThemeId, rgb_to_ansi256, supports_truecolor};
    let bg = match theme.id {
        ThemeId::Ansi => theme.selection_bg,
        ThemeId::Light => {
            if supports_truecolor() {
                ratatui::style::Color::Rgb(190, 218, 250)
            } else {
                ratatui::style::Color::Indexed(rgb_to_ansi256(190, 218, 250))
            }
        }
        _ => {
            if supports_truecolor() {
                ratatui::style::Color::Rgb(42, 74, 118)
            } else {
                ratatui::style::Color::Indexed(rgb_to_ansi256(42, 74, 118))
            }
        }
    };
    Style::default().fg(theme.selection_fg).bg(bg)
}

fn render_prompt_input(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    let prefix_w = 2u16.min(area.width);
    let gutter_area = Rect::new(area.x, area.y, prefix_w, area.height);
    let editor_area = Rect::new(
        area.x.saturating_add(prefix_w),
        area.y,
        area.width.saturating_sub(prefix_w),
        area.height,
    );

    let gutter_style = Style::default()
        .fg(theme.user_prompt)
        .add_modifier(Modifier::BOLD);
    let mut gutter_lines: Vec<Line<'static>> = Vec::with_capacity(area.height as usize);
    for row in 0..area.height {
        if row == 0 {
            gutter_lines.push(Line::from(Span::styled("❯ ", gutter_style)));
        } else {
            gutter_lines.push(Line::from("  "));
        }
    }
    frame.render_widget(Paragraph::new(gutter_lines), gutter_area);

    state.editor.set_style(Style::default().fg(theme.fg));
    state
        .editor
        .set_selection_style(input_selection_style(theme));
    state
        .editor
        .set_cursor_style(if state.active_modal.is_none() {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        });
    if editor_area.width > 0 && editor_area.height > 0 {
        frame.render_widget(&state.editor, editor_area);
    }
}

fn render_footer(frame: &mut Frame, area: Rect, state: &mut TuiState, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let w = area.width as usize;
    let (icon, label) = state.mode.footer_label();
    let mode_color = mode_color(state.mode, theme);

    let bg_count = state.active_background_count();
    let left = format!("  {icon} {label} ");
    let mut line0 = vec![Span::styled(left.clone(), Style::default().fg(mode_color))];
    let mut left_len = left.chars().count();
    let mut bg_click_rect: Option<(u16, u16)> = None;

    if bg_count > 0 {
        let noun = if bg_count == 1 { "shell" } else { "shells" };
        let bg_text = format!("· {bg_count} {noun} · ↓ to manage");
        let bg_x = area.x + left_len as u16;
        let bg_w = bg_text.chars().count() as u16;
        left_len += bg_text.chars().count();
        line0.push(Span::styled("· ", Style::default().fg(theme.rule)));
        line0.push(Span::styled(
            format!("{bg_count} {noun}"),
            Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
        ));
        line0.push(Span::styled(
            " · ↓ to manage",
            Style::default().fg(theme.fg_muted),
        ));
        bg_click_rect = Some((bg_x, bg_w));
    } else {
        let cycle_hint = "(shift+tab to cycle)";
        left_len += cycle_hint.len();
        line0.push(Span::styled(cycle_hint, Style::default().fg(theme.fg_dim)));
    }

    // If the terminal is too short for the second footer line, keep a compact pending badge here.
    if area.height < 2 && state.pending_access_needs > 0 {
        let badge = format!(" · sb:{}", state.pending_access_needs);
        left_len += badge.chars().count();
        line0.push(Span::styled(badge, Style::default().fg(theme.warning)));
    }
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

    if !right_text.is_empty() && w > left_len + right_text.len() + 4 {
        let gap = w - left_len - right_text.len();
        line0.push(Span::raw(" ".repeat(gap)));
        line0.push(Span::styled(right_text, Style::default().fg(theme.fg_dim)));
    }

    let mut lines = vec![Line::from(line0)];
    if area.height >= 2 {
        lines.push(build_sandbox_footer_line(state, w, theme));
    }

    frame.render_widget(Paragraph::new(lines), area);

    if let Some((bg_x, bg_w)) = bg_click_rect {
        state.push_click_region(
            bg_x,
            area.y,
            bg_w.min(area.width.saturating_sub(bg_x.saturating_sub(area.x))),
            1,
            ClickTarget::FooterBackground,
        );
    }
    if area.height >= 2 {
        state.push_click_region(
            area.x,
            area.y + 1,
            area.width,
            1,
            ClickTarget::FooterSandbox,
        );
    }
}

fn clamp_styled_spans(parts: Vec<(String, Style)>, max_w: usize) -> Line<'static> {
    let mut used = 0usize;
    let mut spans = Vec::with_capacity(parts.len());
    for (text, style) in parts {
        if used >= max_w {
            break;
        }
        let rem = max_w - used;
        let len = text.chars().count();
        if len <= rem {
            used += len;
            spans.push(Span::styled(text, style));
        } else {
            spans.push(Span::styled(truncate_chars(&text, rem), style));
            break;
        }
    }
    Line::from(spans)
}

fn build_sandbox_footer_line(state: &TuiState, w: usize, theme: &Theme) -> Line<'static> {
    let policy = &state.sandbox_policy;
    let wasm = policy.wasm_sandbox_label();
    let secrets = policy.secrets_label();
    let cache = policy.cache_label();
    let pending = state.pending_access_needs;

    let muted = Style::default().fg(theme.fg_dim);
    let sep = Style::default().fg(theme.rule);
    let wasm_style = match wasm {
        "on" => Style::default().fg(theme.success),
        "auto" => Style::default().fg(theme.accent_secondary),
        _ => Style::default().fg(theme.warning),
    };
    let secrets_style = if secrets == "off" {
        muted
    } else if secrets.starts_with("ro:") {
        Style::default().fg(theme.success)
    } else {
        Style::default().fg(theme.warning)
    };
    let cache_style = if cache == "off" {
        muted
    } else {
        Style::default().fg(theme.fg_muted)
    };
    let pending_style = Style::default()
        .fg(theme.warning)
        .add_modifier(Modifier::BOLD);

    let full_parts = |hint: &str,
                      wasm_lbl: &str,
                      sec_lbl: &str,
                      sec_val: &str,
                      cache_lbl: &str,
                      cache_val: &str,
                      pending_text: &str|
     -> Vec<(String, Style)> {
        let mut p = vec![
            (format!("  {wasm_lbl}"), muted),
            (wasm.to_string(), wasm_style),
            (" · ".to_string(), sep),
            (sec_lbl.to_string(), muted),
            (sec_val.to_string(), secrets_style),
            (" · ".to_string(), sep),
            (cache_lbl.to_string(), muted),
            (cache_val.to_string(), cache_style),
        ];
        if pending > 0 {
            p.push((" · ".to_string(), sep));
            p.push((pending_text.to_string(), pending_style));
        }
        p.push((hint.to_string(), muted));
        p
    };
    let total_chars =
        |parts: &[(String, Style)]| -> usize { parts.iter().map(|(s, _)| s.chars().count()).sum() };

    let pending_full = format!("{pending} pending");
    let pending_short = format!("{pending}!");
    let tier1 = full_parts(
        " (ctrl+p permissions)",
        "wasm sandbox: ",
        "secrets: ",
        &secrets,
        "cache: ",
        &cache,
        &pending_full,
    );
    if total_chars(&tier1) <= w {
        return Line::from(
            tier1
                .into_iter()
                .map(|(t, s)| Span::styled(t, s))
                .collect::<Vec<_>>(),
        );
    }

    let tier2 = full_parts(
        " (ctrl+p)",
        "wasm sandbox: ",
        "secrets: ",
        &secrets,
        "cache: ",
        &cache,
        &pending_full,
    );
    if total_chars(&tier2) <= w {
        return Line::from(
            tier2
                .into_iter()
                .map(|(t, s)| Span::styled(t, s))
                .collect::<Vec<_>>(),
        );
    }

    let short_sec = truncate_chars(&secrets, 16);
    let short_cache = truncate_chars(&cache, 18);
    let tier3 = full_parts(
        " (ctrl+p)",
        "wasm:",
        "sec:",
        &short_sec,
        "cache:",
        &short_cache,
        &pending_full,
    );
    if total_chars(&tier3) <= w {
        return Line::from(
            tier3
                .into_iter()
                .map(|(t, s)| Span::styled(t, s))
                .collect::<Vec<_>>(),
        );
    }

    let mut tier4 = vec![("  sb:".to_string(), muted), (wasm.to_string(), wasm_style)];
    if pending > 0 {
        tier4.push((" · ".to_string(), sep));
        tier4.push((pending_short, pending_style));
    }
    tier4.push((" (ctrl+p)".to_string(), muted));
    clamp_styled_spans(tier4, w)
}

/// Full-width floating `/` autocomplete popup rendered directly above the prompt bar.
fn render_slash_popup(
    frame: &mut Frame,
    convo_area: Rect,
    hint_area: Rect,
    state: &mut TuiState,
    theme: &Theme,
) {
    let matches: Vec<(String, String, String)> = state
        .filtered_slash_commands()
        .into_iter()
        .map(|it| (it.command.clone(), it.args.clone(), it.description.clone()))
        .collect();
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
    let popup_w = hint_area.width;
    let x = hint_area.x;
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
            Style::default().fg(theme.info).add_modifier(Modifier::BOLD),
        ));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(shown);
    let inner_w = inner.width as usize;

    for (offset, (command, args, description)) in matches.iter().skip(start).take(shown).enumerate()
    {
        let is_sel = start + offset == selected;
        let row_bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };

        let cmd_col = if args.is_empty() {
            command.clone()
        } else {
            format!("{command} {args}")
        };
        let cmd_width = 30.min(inner_w / 2).max(inner_w.min(12));
        let cmd_display = pad_or_truncate(&cmd_col, cmd_width);
        let desc_max = inner_w.saturating_sub(cmd_width + 4);
        let desc_display = truncate_chars(description, desc_max);

        let prefix = if is_sel { " ❯ " } else { "   " };
        let cmd_fg = if is_sel { theme.accent } else { theme.info };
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
        state.push_click_region(
            inner.x,
            inner.y + offset as u16,
            inner.width,
            1,
            ClickTarget::SlashOption(start + offset),
        );
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

pub(crate) fn render_vertical_scrollbar(
    frame: &mut Frame,
    area: Rect,
    total_items: usize,
    viewport_len: usize,
    position: usize,
    theme: &Theme,
) {
    render_vertical_scrollbar_colored(
        frame,
        area,
        total_items,
        viewport_len,
        position,
        theme.rule,
        theme.fg_dim,
    );
}

fn render_vertical_scrollbar_colored(
    frame: &mut Frame,
    area: Rect,
    total_items: usize,
    viewport_len: usize,
    position: usize,
    track_color: ratatui::style::Color,
    thumb_color: ratatui::style::Color,
) {
    if total_items <= viewport_len || area.width == 0 || area.height == 0 {
        return;
    }
    let max_pos = total_items.saturating_sub(viewport_len);
    let mut sb_state = ScrollbarState::new(max_pos.saturating_add(1))
        .viewport_content_length(viewport_len)
        .position(position.min(max_pos));
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .thumb_symbol("┃")
        .track_style(Style::default().fg(track_color))
        .thumb_style(Style::default().fg(thumb_color));
    frame.render_stateful_widget(scrollbar, area, &mut sb_state);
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

/// Expands tabs and strips CR/control characters so ratatui's column counter matches
/// terminal cursor movement (fixing shifted/ghost characters on `Read` tool output).
pub fn sanitize_tui_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\t' => out.push_str("    "),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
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
