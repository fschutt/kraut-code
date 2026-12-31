use crate::tui_v2::render::{
    effort_color, mode_color, pad_or_truncate, render_vertical_scrollbar, styled_diff_line,
    truncate_chars,
};
use crate::tui_v2::theme::{Theme, ThemeId};
use crate::tui_v2::view_model::{
    ActiveModal, ApiErrorKind, ArchiveRow, BackgroundActionKind, BackgroundModalState, ClickTarget,
    ContextStatKind, EffortLevelView, HelpTab, ItemStatus, OverviewData, PermissionModeView,
    PermissionPromptState, SANDBOX_ROW_CACHE_URL, SANDBOX_ROW_SECRETS_STORE, SandboxModalTab,
    TuiState, sandbox_field_rows,
};
use kraut_core::{AccessNeed, AzciActionKind, SandboxPolicy};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Gauge, Padding, Paragraph, Wrap};

/// Dispatches rendering of all interactive modals / overlays.
/// Returns an optional cursor `(x, y)` position when the modal has an active text input.
pub fn render_modal(
    frame: &mut Frame,
    full_area: Rect,
    convo_area: Rect,
    hint_area: Rect,
    state: &mut TuiState,
    modal: &ActiveModal,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let record = |s: &mut TuiState, r: Rect| {
        s.modal_rect = Some((r.x, r.y, r.width, r.height));
    };
    match modal {
        ActiveModal::ApiErrorModal {
            kind,
            provider,
            message,
            warnings,
            selected,
            key_input,
            entering_key,
        } => render_api_error_modal(
            frame,
            full_area,
            state,
            *kind,
            provider,
            message,
            warnings,
            *selected,
            key_input,
            *entering_key,
            theme,
        ),
        ActiveModal::SearchPaymentsModal {
            provider,
            brave_key_status,
            x402_enabled,
            cdp_url,
            rag_adapter_count,
            selected,
        } => {
            render_search_payments_modal(
                frame,
                full_area,
                state,
                provider,
                brave_key_status,
                *x402_enabled,
                cdp_url,
                *rag_adapter_count,
                *selected,
                theme,
            );
            None
        }
        ActiveModal::OverviewModal { data, scroll } => {
            record(state, centered_modal_rect(full_area, 86, 94, 82, 30));
            render_overview_modal(frame, full_area, data, *scroll, theme);
            None
        }
        ActiveModal::ArchiveModal {
            rows,
            selected,
            scroll,
            date_from,
            date_to,
            editing_date,
            progress,
            status,
        } => {
            record(state, centered_modal_rect(full_area, 92, 84, 88, 26));
            render_archive_modal(
                frame,
                full_area,
                rows,
                *selected,
                *scroll,
                date_from,
                date_to,
                *editing_date,
                progress.as_ref().map(|(d, t, m)| (*d, *t, m.as_str())),
                status.as_deref(),
                theme,
            );
            None
        }
        ActiveModal::KevOptInModal { selected, status } => {
            record(state, centered_modal_rect(full_area, 82, 72, 68, 19));
            render_kev_opt_in_modal(frame, full_area, *selected, status.as_deref(), theme);
            None
        }
        ActiveModal::ModelPicker {
            filter,
            selected,
            scroll,
        } => {
            record(state, centered_modal_rect(full_area, 82, 92, 78, 28));
            render_model_picker(frame, full_area, state, filter, *selected, *scroll, theme)
        }
        ActiveModal::EffortPicker { selected } => {
            render_effort_picker(frame, full_area, state, *selected, theme);
            None
        }
        ActiveModal::PermissionsModal {
            tab,
            selected,
            scroll,
        } => {
            render_permissions_modal(frame, full_area, state, *tab, *selected, *scroll, theme);
            None
        }
        ActiveModal::ResumePicker {
            filter,
            selected,
            scroll,
        } => {
            record(state, centered_modal_rect(full_area, 86, 98, 76, 26));
            render_resume_picker(frame, full_area, state, filter, *selected, *scroll, theme)
        }
        ActiveModal::ContextModal { scroll } => {
            record(state, centered_modal_rect(full_area, 76, 82, 66, 20));
            render_context_modal(frame, full_area, state, *scroll, theme);
            None
        }
        ActiveModal::DiffModal {
            title,
            lines,
            scroll,
        } => {
            record(state, centered_modal_rect(full_area, 92, 120, 86, 36));
            render_diff_modal(frame, full_area, title, lines, *scroll, theme);
            None
        }
        ActiveModal::RewindPicker { selected, scroll } => {
            record(state, centered_modal_rect(full_area, 76, 82, 66, 20));
            render_rewind_picker(frame, full_area, state, *selected, *scroll, theme);
            None
        }
        ActiveModal::ConfigModal { selected } => {
            record(state, centered_modal_rect(full_area, 76, 82, 66, 20));
            render_config_modal(frame, full_area, state, *selected, theme);
            None
        }
        ActiveModal::ThemePicker {
            selected,
            original_theme,
        } => {
            record(state, centered_modal_rect(full_area, 76, 82, 66, 20));
            render_theme_picker(frame, full_area, *selected, *original_theme, theme);
            None
        }
        ActiveModal::HelpModal { tab, scroll } => {
            record(state, centered_modal_rect(full_area, 88, 102, 82, 30));
            render_help_modal(frame, full_area, state, *tab, *scroll, theme);
            None
        }
        ActiveModal::UsageModal => {
            record(state, centered_modal_rect(full_area, 88, 100, 80, 28));
            render_usage_modal(frame, full_area, state, theme);
            None
        }
        ActiveModal::AboutModal => {
            record(state, centered_modal_rect(full_area, 84, 92, 80, 24));
            render_about_modal(frame, full_area, state, theme);
            None
        }
        ActiveModal::QrPairingModal {
            offer_text,
            sas_code,
            alpn,
            qr_lines,
            status,
        } => {
            record(state, centered_modal_rect(full_area, 88, 98, 86, 34));
            render_qr_pairing_modal(
                frame, full_area, offer_text, sas_code, alpn, qr_lines, status, theme,
            );
            None
        }
        ActiveModal::ListInspectorModal {
            title,
            subtitle,
            items,
            filter,
            selected,
            scroll,
        } => {
            record(state, centered_modal_rect(full_area, 84, 96, 76, 26));
            render_list_inspector(
                frame,
                full_area,
                title,
                subtitle.as_deref(),
                items,
                filter,
                *selected,
                *scroll,
                theme,
            )
        }
        ActiveModal::PermissionPromptModal(prompt) => {
            record(state, centered_modal_rect(full_area, 80, 86, 60, 18));
            render_permission_prompt(frame, full_area, prompt, theme);
            None
        }
        ActiveModal::BtwOverlay {
            question,
            answer,
            streaming,
            submitted,
        } => {
            let bw = hint_area.width.saturating_sub(4).clamp(28, 86);
            let bmax_h = convo_area.height.clamp(5, 12);
            let bal = if answer.is_empty() {
                0
            } else {
                answer.lines().count().min(6)
            };
            let bh = (4 + bal as u16).min(bmax_h).max(5);
            record(
                state,
                Rect::new(hint_area.x + 2, hint_area.y.saturating_sub(bh), bw, bh),
            );
            render_btw_overlay(
                frame, convo_area, hint_area, question, answer, *streaming, *submitted, theme,
            )
        }
        ActiveModal::SandboxModal {
            tab,
            selected,
            policy,
            editing,
            needs,
            overlay_files,
        } => render_sandbox_modal(
            frame,
            full_area,
            state,
            *tab,
            *selected,
            policy,
            editing.as_ref().map(|(r, s)| (*r, s.as_str())),
            needs,
            overlay_files,
            theme,
        ),
        ActiveModal::RunNetworkModal {
            target,
            options,
            selected,
        } => {
            render_run_network_modal(frame, full_area, state, target, options, *selected, theme);
            None
        }
        ActiveModal::AzciActionModal {
            kind,
            message,
            url,
            options,
            selected,
            retry_target,
            ..
        } => {
            render_azci_action_modal(
                frame,
                full_area,
                state,
                *kind,
                message,
                url.as_deref(),
                options,
                *selected,
                retry_target,
                theme,
            );
            None
        }
        ActiveModal::BackgroundModal(bg) => {
            render_background_modal(frame, full_area, state, bg, theme);
            None
        }
        ActiveModal::ExitConfirmModal { items, selected } => {
            render_exit_confirm_modal(frame, full_area, state, items, *selected, theme);
            None
        }
    }
}

/// Full-width bottom-anchored half-popover matching Claude Code's bottom sheets.
fn bottom_half_popover_rect(area: Rect, desired_h: u16) -> Rect {
    let h = desired_h.min(area.height).max(4.min(area.height));
    let y = area.y + area.height.saturating_sub(h);
    Rect::new(area.x, y, area.width, h)
}

fn half_popover_block(title: &str, footer_hint: &str, theme: &Theme) -> Block<'static> {
    let mut block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(theme.rule))
        .style(Style::default().bg(theme.modal_bg).fg(theme.fg));
    if !title.is_empty() {
        block = block.title(Span::styled(
            format!(" {title} "),
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ));
    }
    if !footer_hint.is_empty() {
        block = block.title_bottom(Line::from(Span::styled(
            format!(" {footer_hint} "),
            Style::default().fg(theme.fg_dim),
        )));
    }
    block
}

fn centered_modal_rect(area: Rect, pct_w: u16, max_w: u16, pct_h: u16, max_h: u16) -> Rect {
    let w = ((area.width as u32 * pct_w as u32) / 100)
        .max(24)
        .min(max_w as u32)
        .min(area.width as u32) as u16;
    let h = ((area.height as u32 * pct_h as u32) / 100)
        .max(8)
        .min(max_h as u32)
        .min(area.height as u32) as u16;
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

fn modal_block(title: &str, footer_hint: &str, theme: &Theme) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.modal_border))
        .style(Style::default().bg(theme.modal_bg).fg(theme.fg))
        .title(Span::styled(
            format!(" {title} "),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::from(Span::styled(
            format!(" {footer_hint} "),
            Style::default().fg(theme.fg_dim),
        )))
}

/// 1. OpenCode-style grouped-by-provider ModelPicker with live search and ●/○ auth dots.
fn render_model_picker(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    filter: &str,
    selected: usize,
    scroll: usize,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let rect = centered_modal_rect(area, 82, 92, 78, 28);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Select Model",
        "type to filter · ↑↓ navigate · enter select · esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 3 || inner.width < 12 {
        return None;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);

    // Search input line
    let search_line = Line::from(vec![
        Span::styled(" ⌕ ", Style::default().fg(theme.accent)),
        if filter.is_empty() {
            Span::styled(
                "Search provider or model…",
                Style::default().fg(theme.fg_dim),
            )
        } else {
            Span::styled(filter.to_string(), Style::default().fg(theme.fg))
        },
    ]);
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![search_line, sep]), chunks[0]);

    let models = state.filtered_models(filter);
    let mut rows: Vec<(bool, Line<'static>)> = Vec::new(); // (is_selected_row, line)
    let mut last_provider = "";
    let mut selected_row_idx = 0usize;
    let w = chunks[1].width as usize;

    if models.is_empty() {
        rows.push((
            false,
            Line::from(Span::styled(
                "  No matching models.",
                Style::default().fg(theme.fg_muted),
            )),
        ));
    } else {
        for (idx, m) in models.iter().enumerate() {
            if m.provider != last_provider {
                last_provider = &m.provider;
                let (dot, dot_col) = if m.authenticated {
                    ("●", theme.success)
                } else {
                    ("○", theme.fg_dim)
                };
                let auth_tag = if m.authenticated {
                    "connected"
                } else {
                    "no key"
                };
                rows.push((
                    false,
                    Line::from(vec![
                        Span::raw("  "),
                        Span::styled(format!("{dot} "), Style::default().fg(dot_col)),
                        Span::styled(
                            m.provider.to_uppercase(),
                            Style::default()
                                .fg(theme.accent_secondary)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!("  ({auth_tag})"), Style::default().fg(theme.fg_dim)),
                    ]),
                ));
            }

            let is_sel = idx == selected;
            if is_sel {
                selected_row_idx = rows.len();
            }
            let is_current = state.model_name == m.display_name || state.model_name == m.model_id;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let prefix = if is_sel { "  ❯ " } else { "    " };
            let active_mark = if is_current { "✓ " } else { "  " };
            let meta = match (&m.context_window, &m.pricing) {
                (Some(ctx), Some(price)) => format!("{ctx} · {price}"),
                (Some(ctx), None) => ctx.clone(),
                (None, Some(price)) => price.clone(),
                (None, None) => String::new(),
            };

            let name_w = (w / 2).max(16);
            let name_col = pad_or_truncate(&m.display_name, name_w);
            let meta_max = w.saturating_sub(6 + name_w + 1);
            let meta_col = truncate_chars(&meta, meta_max);
            let used = 6 + name_col.chars().count() + meta_col.chars().count();
            let tail = " ".repeat(w.saturating_sub(used));

            rows.push((
                is_sel,
                Line::from(vec![
                    Span::styled(prefix, Style::default().fg(theme.accent).bg(bg)),
                    Span::styled(active_mark, Style::default().fg(theme.success).bg(bg)),
                    Span::styled(
                        name_col,
                        Style::default()
                            .fg(if is_sel { theme.selection_fg } else { theme.fg })
                            .bg(bg)
                            .add_modifier(if is_sel {
                                Modifier::BOLD
                            } else {
                                Modifier::empty()
                            }),
                    ),
                    Span::styled(meta_col, Style::default().fg(theme.fg_dim).bg(bg)),
                    Span::styled(tail, Style::default().bg(bg)),
                ]),
            ));
        }
    }

    let vh = chunks[1].height as usize;
    let effective_scroll = if selected_row_idx < scroll {
        selected_row_idx
    } else if selected_row_idx >= scroll + vh {
        selected_row_idx + 1 - vh
    } else {
        scroll
    };

    let total_rows = rows.len();
    let visible: Vec<Line<'static>> = rows
        .into_iter()
        .skip(effective_scroll)
        .take(vh)
        .map(|(_, l)| l)
        .collect();
    frame.render_widget(Paragraph::new(visible), chunks[1]);
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, chunks[1].y, rect.width, chunks[1].height),
        total_rows,
        vh,
        effective_scroll,
        theme,
    );

    let cursor_x =
        chunks[0].x + 3 + (filter.chars().count() as u16).min(chunks[0].width.saturating_sub(4));
    Some((cursor_x, chunks[0].y))
}

/// 2. EffortPicker as a bottom-anchored half-popover with `◉`/`○` radio indicators.
fn render_effort_picker(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    selected: usize,
    theme: &Theme,
) {
    let desired_h = (EffortLevelView::ALL.len() as u16).saturating_add(4);
    let rect = bottom_half_popover_rect(area, desired_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let block = half_popover_block(
        "Reasoning Effort",
        "↑↓/hover navigate · enter/click select · esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines = vec![Line::from("")];
    for (idx, level) in EffortLevelView::ALL.iter().enumerate() {
        let is_sel = idx == selected;
        let is_active = *level == state.effort;
        let bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };
        let radio = if is_active { "◉" } else { "○" };
        let label = pad_or_truncate(level.as_str(), 10);
        let desc = truncate_chars(level.description(), inner.width.saturating_sub(18) as usize);
        let used = 6 + label.chars().count() + desc.chars().count();
        let tail = " ".repeat((inner.width as usize).saturating_sub(used));

        lines.push(Line::from(vec![
            Span::styled(
                if is_sel { " ❯ " } else { "   " },
                Style::default().fg(theme.accent).bg(bg),
            ),
            Span::styled(
                format!("{radio} "),
                Style::default().fg(effort_color(*level, theme)).bg(bg),
            ),
            Span::styled(
                label,
                Style::default()
                    .fg(if is_sel { theme.selection_fg } else { theme.fg })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().bg(bg)),
            Span::styled(desc, Style::default().fg(theme.fg_muted).bg(bg)),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
        if idx + 1 < inner.height as usize {
            state.push_click_region(
                inner.x,
                inner.y + 1 + idx as u16,
                inner.width,
                1,
                ClickTarget::ModalOption(idx),
            );
        }
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// 3. PermissionsModal with mode switcher and allow/deny/ask rules viewer.
fn render_permissions_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    tab: usize,
    selected: usize,
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 78, 84, 72, 22);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Permissions",
        "tab switch view · ↑↓ navigate · enter/click apply mode · esc close",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);

    let tab_style = |active: bool| {
        if active {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(theme.fg_muted)
        }
    };
    let rules_label = format!(
        "Rules ({}/{}/{})",
        state.permission_rules.allow.len(),
        state.permission_rules.deny.len(),
        state.permission_rules.ask.len()
    );
    let tabs = Line::from(vec![
        Span::raw("  "),
        Span::styled("Modes", tab_style(tab == 0)),
        Span::styled("   │   ", Style::default().fg(theme.rule)),
        Span::styled(rules_label.clone(), tab_style(tab == 1)),
    ]);
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![tabs, sep]), chunks[0]);
    state.push_click_region(chunks[0].x + 2, chunks[0].y, 5, 1, ClickTarget::ModalTab(0));
    state.push_click_region(
        chunks[0].x + 14,
        chunks[0].y,
        rules_label.chars().count() as u16,
        1,
        ClickTarget::ModalTab(1),
    );

    let mut lines: Vec<Line<'static>> = Vec::new();
    let w = chunks[1].width as usize;

    if tab == 0 {
        lines.push(Line::from(""));
        for (idx, mode) in PermissionModeView::ALL.iter().enumerate() {
            let is_sel = idx == selected;
            let is_active = *mode == state.mode;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let radio = if is_active { "◉" } else { "○" };
            let name = pad_or_truncate(mode.as_str(), 19);
            let desc = truncate_chars(mode.description(), w.saturating_sub(26));
            let used = 5 + name.chars().count() + desc.chars().count();
            let tail = " ".repeat(w.saturating_sub(used));

            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default().fg(theme.accent).bg(bg),
                ),
                Span::styled(
                    format!("{radio} "),
                    Style::default().fg(mode_color(*mode, theme)).bg(bg),
                ),
                Span::styled(
                    name,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(desc, Style::default().fg(theme.fg_muted).bg(bg)),
                Span::styled(tail, Style::default().bg(bg)),
            ]));
            if idx + 1 < chunks[1].height as usize {
                state.push_click_region(
                    chunks[1].x,
                    chunks[1].y + 1 + idx as u16,
                    chunks[1].width,
                    1,
                    ClickTarget::ModalOption(idx),
                );
            }
        }
    } else {
        push_rule_section(
            &mut lines,
            "Allow",
            &state.permission_rules.allow,
            theme.success,
            theme,
        );
        push_rule_section(
            &mut lines,
            "Ask",
            &state.permission_rules.ask,
            theme.warning,
            theme,
        );
        push_rule_section(
            &mut lines,
            "Deny",
            &state.permission_rules.deny,
            theme.error,
            theme,
        );
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll as u16, 0)),
        chunks[1],
    );
}

fn push_rule_section(
    lines: &mut Vec<Line<'static>>,
    title: &str,
    rules: &[String],
    color: ratatui::style::Color,
    theme: &Theme,
) {
    lines.push(Line::from(vec![
        Span::raw("  "),
        Span::styled(
            format!("{title} ({})", rules.len()),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ]));
    if rules.is_empty() {
        lines.push(Line::from(Span::styled(
            "    (none configured)",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        for r in rules {
            lines.push(Line::from(vec![
                Span::styled("    • ", Style::default().fg(color)),
                Span::styled(r.clone(), Style::default().fg(theme.fg)),
            ]));
        }
    }
    lines.push(Line::from(""));
}

/// 4. ResumePicker with search filter, preview snippet, message count, and timestamp.
fn render_resume_picker(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    filter: &str,
    selected: usize,
    scroll: usize,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let rect = centered_modal_rect(area, 86, 98, 76, 26);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Resume Session",
        "type to filter · ↑↓ navigate · enter resume · esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 3 {
        return None;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);

    let search = Line::from(vec![
        Span::styled(" ⌕ ", Style::default().fg(theme.accent)),
        if filter.is_empty() {
            Span::styled("Filter sessions…", Style::default().fg(theme.fg_dim))
        } else {
            Span::styled(filter.to_string(), Style::default().fg(theme.fg))
        },
    ]);
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![search, sep]), chunks[0]);

    let sessions = state.filtered_sessions(filter);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let w = chunks[1].width as usize;

    if sessions.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No saved sessions found.",
            Style::default().fg(theme.fg_muted),
        )));
    } else {
        for (idx, s) in sessions.iter().enumerate() {
            let is_sel = idx == selected;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let title_w = w.saturating_sub(28).max(16);
            let title_col = pad_or_truncate(&s.title, title_w);
            let meta = format!("{} msgs · {}", s.message_count, s.updated_at);
            let meta_col = truncate_chars(&meta, w.saturating_sub(title_w + 5));
            let tail1 = " ".repeat(
                w.saturating_sub(3 + title_col.chars().count() + 1 + meta_col.chars().count()),
            );

            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default().fg(theme.accent).bg(bg),
                ),
                Span::styled(
                    title_col,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" ", Style::default().bg(bg)),
                Span::styled(meta_col, Style::default().fg(theme.fg_dim).bg(bg)),
                Span::styled(tail1, Style::default().bg(bg)),
            ]));

            let preview = truncate_chars(&s.preview, w.saturating_sub(5));
            let tail2 = " ".repeat(w.saturating_sub(3 + preview.chars().count()));
            lines.push(Line::from(vec![
                Span::styled("   ", Style::default().bg(bg)),
                Span::styled(preview, Style::default().fg(theme.fg_muted).bg(bg)),
                Span::styled(tail2, Style::default().bg(bg)),
            ]));
        }
    }

    let total_lines = lines.len();
    let vh = chunks[1].height as usize;
    let line_scroll = (scroll * 2).min(total_lines.saturating_sub(vh));
    frame.render_widget(
        Paragraph::new(lines).scroll((line_scroll as u16, 0)),
        chunks[1],
    );
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, chunks[1].y, rect.width, chunks[1].height),
        total_lines,
        vh,
        line_scroll,
        theme,
    );

    let cursor_x =
        chunks[0].x + 3 + (filter.chars().count() as u16).min(chunks[0].width.saturating_sub(4));
    Some((cursor_x, chunks[0].y))
}

/// 5. ContextModal with native Gauge token breakdown bars.
fn render_context_modal(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 76, 82, 66, 20);
    frame.render_widget(Clear, rect);
    let block = modal_block("Context Usage", "↑↓ scroll · esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height == 0 || inner.width < 8 {
        return;
    }

    let total: u64 = state
        .context_stats
        .iter()
        .map(|s| s.tokens)
        .sum::<u64>()
        .max(state.usage.context_limit)
        .max(1);
    let used: u64 = state
        .context_stats
        .iter()
        .filter(|s| s.kind != ContextStatKind::Free)
        .map(|s| s.tokens)
        .sum();
    let total_ratio = (used as f64 / total as f64).clamp(0.0, 1.0);
    let total_ratio = if total_ratio.is_finite() {
        total_ratio
    } else {
        0.0
    };
    let pct = (total_ratio * 100.0).round().clamp(0.0, 100.0) as u16;

    enum ContextRow {
        Line(Line<'static>),
        TotalGauge,
        StatGauge {
            label: String,
            tokens: u64,
            pct: f64,
            ratio: f64,
            color: ratatui::style::Color,
        },
    }

    let mut rows = vec![
        ContextRow::Line(Line::from("")),
        ContextRow::Line(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                format!(
                    "{}/{} tokens ({pct}%)",
                    format_tokens(used),
                    format_tokens(total)
                ),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  {}", state.model_name),
                Style::default().fg(theme.fg_muted),
            ),
        ])),
        ContextRow::Line(Line::from("")),
        ContextRow::TotalGauge,
        ContextRow::Line(Line::from("")),
    ];

    if state.context_stats.is_empty() {
        rows.push(ContextRow::Line(Line::from(Span::styled(
            "  No context breakdown available yet.",
            Style::default().fg(theme.fg_muted),
        ))));
    } else {
        for stat in &state.context_stats {
            let ratio = (stat.tokens as f64 / total as f64).clamp(0.0, 1.0);
            let ratio = if ratio.is_finite() { ratio } else { 0.0 };
            rows.push(ContextRow::StatGauge {
                label: stat.label.clone(),
                tokens: stat.tokens,
                pct: ratio * 100.0,
                ratio,
                color: context_stat_color(stat.kind, theme),
            });
        }
    }

    let total_rows = rows.len();
    let vh = inner.height as usize;
    let eff_scroll = scroll.min(total_rows.saturating_sub(vh));

    for (offset, row) in rows.into_iter().skip(eff_scroll).take(vh).enumerate() {
        let row_y = inner.y + offset as u16;
        match row {
            ContextRow::Line(line) => {
                frame.render_widget(
                    Paragraph::new(line),
                    Rect::new(inner.x, row_y, inner.width, 1),
                );
            }
            ContextRow::TotalGauge => {
                let gauge_w = inner.width.saturating_sub(4).min(64);
                if gauge_w >= 4 {
                    let gauge = Gauge::default()
                        .use_unicode(true)
                        .ratio(total_ratio)
                        .gauge_style(Style::default().fg(theme.accent).bg(theme.selection_bg))
                        .label(Span::raw(format!("{pct}%")));
                    frame.render_widget(gauge, Rect::new(inner.x + 2, row_y, gauge_w, 1));
                }
            }
            ContextRow::StatGauge {
                label,
                tokens,
                pct: spct,
                ratio,
                color,
            } => {
                let label_col = pad_or_truncate(&label, 18);
                let metrics = format!("{:>7}  {:>5.1}%  ", format_tokens(tokens), spct);
                let prefix_line = Line::from(vec![
                    Span::styled("  ■ ", Style::default().fg(color)),
                    Span::styled(label_col, Style::default().fg(theme.fg)),
                    Span::styled(metrics, Style::default().fg(theme.fg_muted)),
                ]);
                let prefix_w = (4 + 18 + 17).min(inner.width as usize) as u16;
                frame.render_widget(
                    Paragraph::new(prefix_line),
                    Rect::new(inner.x, row_y, prefix_w, 1),
                );
                let bar_w = inner.width.saturating_sub(prefix_w + 2).min(24);
                if bar_w >= 4 {
                    let glabel = if bar_w >= 8 {
                        format!("{spct:.1}%")
                    } else {
                        format!("{spct:.0}%")
                    };
                    let gauge = Gauge::default()
                        .use_unicode(true)
                        .ratio(ratio)
                        .gauge_style(Style::default().fg(color).bg(theme.selection_bg))
                        .label(Span::raw(glabel));
                    frame.render_widget(gauge, Rect::new(inner.x + prefix_w, row_y, bar_w, 1));
                }
            }
        }
    }

    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, inner.y, rect.width, inner.height),
        total_rows,
        vh,
        eff_scroll,
        theme,
    );
}

fn context_stat_color(kind: ContextStatKind, theme: &Theme) -> ratatui::style::Color {
    match kind {
        ContextStatKind::System => theme.chart_system,
        ContextStatKind::ContextFiles => theme.chart_context,
        ContextStatKind::Messages => theme.chart_messages,
        ContextStatKind::Thinking => theme.chart_thinking,
        ContextStatKind::Tools => theme.chart_tools,
        ContextStatKind::Free => theme.chart_free,
    }
}

/// 6. DiffModal scrollable colored unified diff viewer.
fn render_diff_modal(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    diff_lines: &[crate::tui_v2::view_model::DiffLine],
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 92, 120, 86, 36);
    frame.render_widget(Clear, rect);
    let block = modal_block(title, "↑↓/j/k scroll · PgUp/PgDn page · esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if diff_lines.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "  No diff changes to display.",
                Style::default().fg(theme.fg_muted),
            ))),
            inner,
        );
        return;
    }

    let vh = inner.height as usize;
    let max_scroll = diff_lines.len().saturating_sub(vh);
    let start = scroll.min(max_scroll);

    let lines: Vec<Line<'static>> = diff_lines
        .iter()
        .skip(start)
        .take(vh)
        .map(|dl| styled_diff_line(dl, theme, " "))
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, inner.y, rect.width, inner.height),
        diff_lines.len(),
        vh,
        start,
        theme,
    );
}

/// 7. RewindPicker checkpoint restorer.
fn render_rewind_picker(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    selected: usize,
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 78, 88, 68, 22);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Rewind to Checkpoint",
        "↑↓ navigate · enter restore files · esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines = Vec::new();
    let w = inner.width as usize;

    if state.checkpoints.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  No checkpoints recorded in this session yet.",
            Style::default().fg(theme.fg_muted),
        )));
    } else {
        for (idx, cp) in state.checkpoints.iter().enumerate() {
            let is_sel = idx == selected;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let title = format!("Turn {} · {}", cp.turn_index, cp.label);
            let meta = format!("{} files · {}", cp.files_changed.len(), cp.timestamp);
            let title_col = pad_or_truncate(&title, w.saturating_sub(24).max(16));
            let meta_col = truncate_chars(&meta, w.saturating_sub(title_col.chars().count() + 4));
            let tail1 = " ".repeat(
                w.saturating_sub(3 + title_col.chars().count() + 1 + meta_col.chars().count()),
            );
            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default().fg(theme.accent).bg(bg),
                ),
                Span::styled(
                    title_col,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" ", Style::default().bg(bg)),
                Span::styled(meta_col, Style::default().fg(theme.fg_dim).bg(bg)),
                Span::styled(tail1, Style::default().bg(bg)),
            ]));

            let summary = truncate_chars(&cp.summary, w.saturating_sub(5));
            let tail2 = " ".repeat(w.saturating_sub(3 + summary.chars().count()));
            lines.push(Line::from(vec![
                Span::styled("   ", Style::default().bg(bg)),
                Span::styled(summary, Style::default().fg(theme.fg_muted).bg(bg)),
                Span::styled(tail2, Style::default().bg(bg)),
            ]));
        }
    }

    frame.render_widget(
        Paragraph::new(lines).scroll(((scroll * 2) as u16, 0)),
        inner,
    );
}

/// 8. ConfigModal interactive settings screen.
fn render_config_modal(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    selected: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 72, 76, 62, 18);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Settings",
        "↑↓ navigate · ←/→ or enter change · esc close",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let cfg = &state.config;
    let rows: Vec<(&str, String, &str)> = vec![
        (
            "Theme",
            cfg.theme.display_name().to_string(),
            "Color palette (/theme)",
        ),
        (
            "Fast mode",
            on_off(cfg.fast_mode),
            "Prefer faster response latency",
        ),
        (
            "Focus mode",
            on_off(cfg.focus_mode),
            "Compact header & output (ctrl+o)",
        ),
        (
            "Scroll speed",
            format!("{} lines", cfg.scroll_speed),
            "Wheel / arrow step size",
        ),
        (
            "Thinking display",
            if cfg.show_thinking {
                "expanded".to_string()
            } else {
                "collapsed".to_string()
            },
            "Show extended thinking blocks",
        ),
        (
            "Output style",
            cfg.output_style.as_str().to_string(),
            "Assistant response verbosity",
        ),
        (
            "Keybindings",
            cfg.keybindings_preset.as_str().to_string(),
            "Navigation key preset",
        ),
        (
            "Mouse capture",
            on_off(cfg.mouse_capture),
            "Click tools to expand (off = drag-select)",
        ),
    ];

    let w = inner.width as usize;
    let mut lines = vec![Line::from("")];
    for (idx, (name, value, desc)) in rows.iter().enumerate() {
        let is_sel = idx == selected;
        let bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };
        let name_col = pad_or_truncate(name, 20);
        let val_col = pad_or_truncate(value, 18);
        let desc_col = truncate_chars(desc, w.saturating_sub(42));
        let used =
            3 + name_col.chars().count() + val_col.chars().count() + desc_col.chars().count();
        let tail = " ".repeat(w.saturating_sub(used));

        lines.push(Line::from(vec![
            Span::styled(
                if is_sel { " ❯ " } else { "   " },
                Style::default().fg(theme.accent).bg(bg),
            ),
            Span::styled(
                name_col,
                Style::default()
                    .fg(if is_sel { theme.selection_fg } else { theme.fg })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(val_col, Style::default().fg(theme.accent).bg(bg)),
            Span::styled(desc_col, Style::default().fg(theme.fg_dim).bg(bg)),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// 9. ThemePicker with live preview while navigating Up/Down.
fn render_theme_picker(
    frame: &mut Frame,
    area: Rect,
    selected: usize,
    original_theme: ThemeId,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 72, 78, 66, 18);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Theme (live preview)",
        "↑↓ preview · enter apply · esc revert",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let w = inner.width as usize;
    let mut lines = vec![Line::from("")];
    for (idx, id) in ThemeId::ALL.iter().enumerate() {
        let is_sel = idx == selected;
        let is_orig = *id == original_theme;
        let bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };
        let p = id.palette();
        let name = pad_or_truncate(id.display_name(), 18);
        let mark = if is_orig { " (saved)" } else { "" };
        let desc = truncate_chars(&format!("{}{mark}", id.description()), w.saturating_sub(32));
        let used = 12 + name.chars().count() + desc.chars().count();
        let tail = " ".repeat(w.saturating_sub(used));

        lines.push(Line::from(vec![
            Span::styled(
                if is_sel { " ❯ " } else { "   " },
                Style::default().fg(theme.accent).bg(bg),
            ),
            Span::styled("●", Style::default().fg(p.accent).bg(bg)),
            Span::styled("●", Style::default().fg(p.accent_secondary).bg(bg)),
            Span::styled("●", Style::default().fg(p.info).bg(bg)),
            Span::styled("●", Style::default().fg(p.warning).bg(bg)),
            Span::styled("  ", Style::default().bg(bg)),
            Span::styled(
                name,
                Style::default()
                    .fg(if is_sel { theme.selection_fg } else { theme.fg })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", Style::default().bg(bg)),
            Span::styled(desc, Style::default().fg(theme.fg_muted).bg(bg)),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::raw("   "),
        Span::styled("Preview: ", Style::default().fg(theme.fg_dim)),
        Span::styled("❯ ", Style::default().fg(theme.user_prompt)),
        Span::styled(
            "fn main() ",
            Style::default().fg(theme.code_fg).bg(theme.code_bg),
        ),
        Span::styled(
            "+added ",
            Style::default().fg(theme.diff_add_fg).bg(theme.diff_add_bg),
        ),
        Span::styled(
            "-removed",
            Style::default().fg(theme.diff_del_fg).bg(theme.diff_del_bg),
        ),
    ]));

    frame.render_widget(Paragraph::new(lines), inner);
}

/// 10. HelpModal tabbed: Slash Commands, Keybindings, CLI Flags, Providers.
fn render_help_modal(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    tab: HelpTab,
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 86, 98, 78, 28);
    frame.render_widget(Clear, rect);
    let hint = if tab == HelpTab::Docs {
        "tab/←/→ switch tab · 1-6 or [/] doc · ↑↓ scroll · esc close"
    } else {
        "tab/←/→ switch tab · ↑↓ scroll · esc close"
    };
    let block = modal_block("Help", hint, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);

    let mut tab_spans = vec![Span::raw("  ")];
    for (i, t) in HelpTab::ALL.iter().enumerate() {
        if i > 0 {
            tab_spans.push(Span::styled("  │  ", Style::default().fg(theme.rule)));
        }
        let st = if *t == tab {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(theme.fg_muted)
        };
        tab_spans.push(Span::styled(t.label(), st));
    }
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![Line::from(tab_spans), sep]), chunks[0]);

    let w = chunks[1].width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    match tab {
        HelpTab::SlashCommands => {
            for cmd in &state.slash_commands {
                let left = if cmd.args.is_empty() {
                    cmd.command.clone()
                } else {
                    format!("{} {}", cmd.command, cmd.args)
                };
                lines.push(kv_line(&left, &cmd.description, 28, w, theme));
            }
        }
        HelpTab::Keybindings => {
            let keys = [
                ("Enter", "Submit prompt or accept selection"),
                ("Shift+Enter / Ctrl+J", "Insert newline in prompt"),
                ("Shift+Tab", "Cycle permission mode"),
                ("Tab", "Accept slash autocomplete"),
                ("Up / Down", "History or popup navigation"),
                ("PgUp / PgDn", "Scroll transcript"),
                ("End / Home", "Jump to bottom / top"),
                ("Ctrl+O", "Toggle focus mode"),
                ("Ctrl+P", "Open Sandbox Permissions modal"),
                ("Ctrl+T", "Expand / collapse tool outputs"),
                ("Ctrl+L", "Clear transcript screen"),
                ("Ctrl+W", "Delete previous word"),
                ("Ctrl+A / Ctrl+E", "Start / end of input"),
                ("Esc", "Close modal, popup, or interrupt"),
                ("Ctrl+C / Ctrl+D", "Quit (double Ctrl+C while busy)"),
            ];
            for (k, d) in keys {
                lines.push(kv_line(k, d, 24, w, theme));
            }
        }
        HelpTab::CliFlags => {
            for item in &state.cli_flags_help {
                lines.push(kv_line(&item.key, &item.value, 32, w, theme));
            }
        }
        HelpTab::Providers => {
            for item in &state.providers_help {
                let (dot, col) = status_dot(item.status, theme);
                lines.push(Line::from(vec![
                    Span::styled(format!("  {dot} "), Style::default().fg(col)),
                    Span::styled(
                        pad_or_truncate(&item.key, 20),
                        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        truncate_chars(&item.value, w.saturating_sub(26)),
                        Style::default().fg(theme.fg_muted),
                    ),
                ]));
            }
        }
        HelpTab::Docs => {
            let docs = kraut_core::BUILTIN_DOCS;
            let active_idx = state.help_doc_idx.min(docs.len().saturating_sub(1));
            let mut topic_spans = vec![Span::raw("  ")];
            for (i, d) in docs.iter().enumerate() {
                if i > 0 {
                    topic_spans.push(Span::styled("  ", Style::default()));
                }
                let st = if i == active_idx {
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.fg_dim)
                };
                topic_spans.push(Span::styled(format!("[{}] {}", i + 1, d.slug), st));
            }
            lines.push(Line::from(topic_spans));
            lines.push(Line::from(Span::styled(
                format!("  {}", "─".repeat(w.saturating_sub(4))),
                Style::default().fg(theme.rule),
            )));
            if let Some(doc) = docs.get(active_idx) {
                let mut md_lines: Vec<Line<'static>> = Vec::new();
                crate::tui_v2::render::render_markdown_wrapped(
                    doc.markdown,
                    theme,
                    w.saturating_sub(2),
                    &mut md_lines,
                );
                lines.extend(md_lines);
            }
        }
    }

    let total_lines = lines.len();
    let vh = chunks[1].height as usize;
    let eff_scroll = scroll.min(total_lines.saturating_sub(vh));
    frame.render_widget(
        Paragraph::new(lines).scroll((eff_scroll as u16, 0)),
        chunks[1],
    );
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, chunks[1].y, rect.width, chunks[1].height),
        total_lines,
        vh,
        eff_scroll,
        theme,
    );
}

/// 11. UsageModal showing current session usage, multi-period spend, color-coded
///     provider cost share gauges, and breakdowns by provider and model.
fn render_usage_modal(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    let rect = centered_modal_rect(area, 88, 100, 80, 28);
    frame.render_widget(Clear, rect);
    let block = modal_block("Usage & Cost", "↑↓ scroll · esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height == 0 || inner.width < 12 {
        return;
    }

    enum UsageRow {
        Line(Line<'static>),
        ProviderGauge {
            provider: String,
            ratio: f64,
            label: String,
            color: ratatui::style::Color,
        },
    }

    let u = &state.usage;
    let sum = &state.usage_summary;
    let w = inner.width as usize;
    let active_pcolor = theme.provider_color(&state.provider_name);
    let rule_line = || {
        Line::from(Span::styled(
            format!("  {}", "─".repeat(w.saturating_sub(4))),
            Style::default().fg(theme.rule),
        ))
    };

    let mut rows = vec![
        UsageRow::Line(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                "Current Session",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  {}", state.session_id),
                Style::default().fg(theme.fg_dim),
            ),
        ])),
        UsageRow::Line(Line::from(vec![
            Span::styled(
                format!("  {:<20}", "Model"),
                Style::default().fg(theme.fg_muted),
            ),
            Span::styled("● ", Style::default().fg(active_pcolor)),
            Span::styled(
                state.provider_name.as_str(),
                Style::default()
                    .fg(active_pcolor)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(":{}  ({})", state.model_name, state.effort.as_str()),
                Style::default().fg(theme.fg),
            ),
        ])),
        UsageRow::Line(kv_line(
            "Turns / Tokens",
            &format!(
                "{} turn(s)  ·  {} (in {} · out {} · cache r/w {}/{})",
                u.turn_count,
                format_tokens(u.total_tokens()),
                format_tokens(u.input_tokens),
                format_tokens(u.output_tokens),
                format_tokens(u.cache_read_tokens),
                format_tokens(u.cache_write_tokens),
            ),
            20,
            w,
            theme,
        )),
        UsageRow::Line(kv_line(
            "Session Cost / Ctx",
            &format!(
                "${:.4} USD  ·  ctx {}/{} ({}%)",
                u.cost_usd,
                format_tokens(u.context_used),
                format_tokens(u.context_limit),
                u.context_percent()
            ),
            20,
            w,
            theme,
        )),
        UsageRow::Line(Line::from("")),
        UsageRow::Line(rule_line()),
        UsageRow::Line(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                "Local Spend (All Providers)",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
    ];

    let pw = sum
        .by_provider
        .iter()
        .map(|r| r.provider.len())
        .max()
        .unwrap_or(0)
        .clamp(8, 18);

    if sum.total_turns == 0 {
        rows.push(UsageRow::Line(Line::from(Span::styled(
            "  No historical usage recorded in ~/.kraut/usage.jsonl yet.",
            Style::default().fg(theme.fg_dim),
        ))));
    } else {
        let all_tokens = sum
            .total_input_tokens
            .saturating_add(sum.total_output_tokens)
            .saturating_add(sum.total_cache_read_tokens)
            .saturating_add(sum.total_cache_write_tokens);
        rows.push(UsageRow::Line(Line::from(vec![
            Span::raw("  "),
            Span::styled("Today ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                format!("${:.4}", sum.today_cost_usd),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ({})  ·  ", format_tokens(sum.today_tokens)),
                Style::default().fg(theme.fg_dim),
            ),
            Span::styled("7d ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                format!("${:.4}", sum.last_7d_cost_usd),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" ({})  ·  ", format_tokens(sum.last_7d_tokens)),
                Style::default().fg(theme.fg_dim),
            ),
            Span::styled("Month ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                format!("${:.4}", sum.this_month_cost_usd),
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ),
        ])));
        rows.push(UsageRow::Line(Line::from(vec![
            Span::raw("  "),
            Span::styled("All-time ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                format!("${:.4} USD", sum.total_cost_usd),
                Style::default()
                    .fg(theme.success)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  ·  {} tokens  ·  {} turns  ·  {} session(s)",
                    format_tokens(all_tokens),
                    sum.total_turns,
                    sum.unique_sessions
                ),
                Style::default().fg(theme.fg_muted),
            ),
        ])));

        // Per-provider native Gauge cost-share bars.
        if !sum.by_provider.is_empty() {
            rows.push(UsageRow::Line(Line::from("")));
            for row in &sum.by_provider {
                let raw_ratio = if sum.total_cost_usd > 0.0 {
                    row.cost_usd / sum.total_cost_usd
                } else {
                    row.turns as f64 / sum.total_turns.max(1) as f64
                };
                let ratio = if raw_ratio.is_finite() {
                    raw_ratio.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                rows.push(UsageRow::ProviderGauge {
                    provider: row.provider.clone(),
                    ratio,
                    label: format!("{:.1}%", ratio * 100.0),
                    color: theme.provider_color(&row.provider),
                });
            }
        }

        // By Provider table with distinct provider colors.
        if !sum.by_provider.is_empty() {
            rows.push(UsageRow::Line(Line::from("")));
            rows.push(UsageRow::Line(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    "By Provider",
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
            ])));
            rows.push(UsageRow::Line(Line::from(Span::styled(
                format!(
                    "    {:<pw$}  {:>5}  {:>7}  {:>7}  {:>9}  {:>5}",
                    "Provider", "Turns", "In", "Out", "Cost", "Share"
                ),
                Style::default().fg(theme.fg_dim),
            ))));
            for row in &sum.by_provider {
                let pcolor = theme.provider_color(&row.provider);
                let pct = if sum.total_cost_usd > 0.0 {
                    (row.cost_usd / sum.total_cost_usd) * 100.0
                } else {
                    (row.turns as f64 / sum.total_turns.max(1) as f64) * 100.0
                };
                let name: String = row.provider.chars().take(pw).collect();
                rows.push(UsageRow::Line(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("● ", Style::default().fg(pcolor)),
                    Span::styled(
                        format!("{name:<pw$}"),
                        Style::default().fg(pcolor).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "  {:>5}  {:>7}  {:>7}  {:>9}  {:>4.1}%",
                            row.turns,
                            format_tokens(row.input_tokens),
                            format_tokens(row.output_tokens),
                            format!("${:.4}", row.cost_usd),
                            pct
                        ),
                        Style::default().fg(theme.fg),
                    ),
                ])));
            }
        }

        // By Model table tinted by each model's owning provider color.
        if !sum.by_model.is_empty() {
            rows.push(UsageRow::Line(Line::from("")));
            rows.push(UsageRow::Line(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    "By Model",
                    Style::default()
                        .fg(theme.accent_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
            ])));
            let mw = w.saturating_sub(38).clamp(14, 30);
            rows.push(UsageRow::Line(Line::from(Span::styled(
                format!(
                    "    {:<mw$}  {:>5}  {:>7}  {:>9}  {:>5}",
                    "Model", "Turns", "Tokens", "Cost", "Share"
                ),
                Style::default().fg(theme.fg_dim),
            ))));
            for row in &sum.by_model {
                let pcolor = theme.provider_color(&row.provider);
                let pct = if sum.total_cost_usd > 0.0 {
                    (row.cost_usd / sum.total_cost_usd) * 100.0
                } else {
                    (row.turns as f64 / sum.total_turns.max(1) as f64) * 100.0
                };
                let full = format!("{}:{}", row.provider, row.model);
                let label: String = if full.chars().count() > mw {
                    let keep = mw.saturating_sub(1);
                    format!("{}…", full.chars().take(keep).collect::<String>())
                } else {
                    full
                };
                let tokens = row
                    .input_tokens
                    .saturating_add(row.output_tokens)
                    .saturating_add(row.cache_read_tokens)
                    .saturating_add(row.cache_write_tokens);
                rows.push(UsageRow::Line(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("● ", Style::default().fg(pcolor)),
                    Span::styled(format!("{label:<mw$}"), Style::default().fg(pcolor)),
                    Span::styled(
                        format!(
                            "  {:>5}  {:>7}  {:>9}  {:>4.1}%",
                            row.turns,
                            format_tokens(tokens),
                            format!("${:.4}", row.cost_usd),
                            pct
                        ),
                        Style::default().fg(theme.fg),
                    ),
                ])));
            }
        }
    }

    let total_rows = rows.len();
    let vh = inner.height as usize;
    let eff_scroll = state.usage_scroll.min(total_rows.saturating_sub(vh));
    let prefix_w = (4 + pw + 2).min(inner.width as usize) as u16;
    let gauge_w = inner.width.saturating_sub(prefix_w + 2).min(48);

    for (offset, row) in rows.into_iter().skip(eff_scroll).take(vh).enumerate() {
        let row_y = inner.y + offset as u16;
        match row {
            UsageRow::Line(line) => {
                frame.render_widget(
                    Paragraph::new(line),
                    Rect::new(inner.x, row_y, inner.width, 1),
                );
            }
            UsageRow::ProviderGauge {
                provider,
                ratio,
                label,
                color,
            } => {
                let name = pad_or_truncate(&provider, pw);
                let p_line = Line::from(vec![
                    Span::raw("  "),
                    Span::styled("● ", Style::default().fg(color)),
                    Span::styled(
                        format!("{name}  "),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                ]);
                frame.render_widget(
                    Paragraph::new(p_line),
                    Rect::new(inner.x, row_y, prefix_w, 1),
                );
                if gauge_w >= 6 {
                    let gauge = Gauge::default()
                        .use_unicode(true)
                        .ratio(ratio)
                        .gauge_style(Style::default().fg(color).bg(theme.selection_bg))
                        .label(Span::raw(label));
                    frame.render_widget(gauge, Rect::new(inner.x + prefix_w, row_y, gauge_w, 1));
                }
            }
        }
    }

    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, inner.y, rect.width, inner.height),
        total_rows,
        vh,
        eff_scroll,
        theme,
    );
}

const ABOUT_OURLADY_GRID: &str = include_str!("../../../../art/ourlady-about.grid");

fn marian_tone_color(level: u8, theme: &Theme) -> Option<ratatui::style::Color> {
    use ratatui::style::Color;
    match (level, theme.id) {
        (0, _) => None,
        (1, crate::tui_v2::theme::ThemeId::Ansi) => Some(Color::Blue),
        (2, crate::tui_v2::theme::ThemeId::Ansi) => Some(Color::Cyan),
        (3, crate::tui_v2::theme::ThemeId::Ansi) => Some(Color::LightCyan),
        (1, crate::tui_v2::theme::ThemeId::Light) => Some(Color::Rgb(120, 162, 212)),
        (2, crate::tui_v2::theme::ThemeId::Light) => Some(Color::Rgb(42, 108, 196)),
        (3, crate::tui_v2::theme::ThemeId::Light) => Some(Color::Rgb(18, 68, 148)),
        (1, _) => Some(Color::Rgb(52, 92, 146)),
        (2, _) => Some(Color::Rgb(96, 168, 240)),
        (_, _) => Some(Color::Rgb(184, 226, 255)),
    }
}

/// Renders a 4-shade editable pixel grid (`.`, `1`, `2`, `3`) as crisp truecolor
/// Unicode half-blocks (`▀`, `▄`, `█`) — 2 vertical pixels per terminal row.
pub(crate) fn render_pixel_grid_rows(grid: &str, theme: &Theme) -> Vec<Vec<Span<'static>>> {
    let px_rows: Vec<Vec<u8>> = grid
        .lines()
        .map(|l| {
            l.bytes()
                .map(|b| match b {
                    b'1' => 1,
                    b'2' => 2,
                    b'3' => 3,
                    _ => 0,
                })
                .collect()
        })
        .collect();
    let width = px_rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::with_capacity(px_rows.len().div_ceil(2));
    for pair in px_rows.chunks(2) {
        let top_row = &pair[0];
        let bot_row = pair.get(1);
        let mut spans = Vec::with_capacity(width);
        for x in 0..width {
            let t = top_row.get(x).copied().unwrap_or(0);
            let b = bot_row.and_then(|r| r.get(x).copied()).unwrap_or(0);
            let tc = marian_tone_color(t, theme);
            let bc = marian_tone_color(b, theme);
            match (tc, bc) {
                (None, None) => spans.push(Span::raw(" ")),
                (Some(fg), None) => spans.push(Span::styled("▀", Style::default().fg(fg))),
                (None, Some(fg)) => spans.push(Span::styled("▄", Style::default().fg(fg))),
                (Some(fg), Some(bg)) if fg == bg => {
                    spans.push(Span::styled("█", Style::default().fg(fg)))
                }
                (Some(fg), Some(bg)) => {
                    spans.push(Span::styled("▀", Style::default().fg(fg).bg(bg)))
                }
            }
        }
        out.push(spans);
    }
    out
}

/// About & version dialog displaying the shaded Our Lady half-block pixel art beside
/// detailed build, binary SHA-384, and PQC signing status.
fn render_about_modal(frame: &mut Frame, area: Rect, state: &TuiState, theme: &Theme) {
    let rect = centered_modal_rect(area, 88, 92, 84, 22);
    frame.render_widget(Clear, rect);
    let block = modal_block("About Kraut Code", "esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let sha384 = kraut_core::program_sha384();
    let (sha_hi, sha_lo) = if sha384.len() >= 96 {
        (&sha384[..48], &sha384[48..96])
    } else if !sha384.is_empty() {
        (sha384.as_str(), "")
    } else {
        ("(unavailable)", "")
    };
    let pqc_status = if kraut_core::PQC_ROOT_PUBLIC_KEYS.is_empty() {
        "Suite 4 -> Suite 3 (unpinned dev build)".to_string()
    } else {
        format!(
            "Suite 4 -> Suite 3 ({} root key(s) pinned)",
            kraut_core::PQC_ROOT_PUBLIC_KEYS.len()
        )
    };
    let install_kind = kraut_core::InstallKind::detect().description();
    let platform = format!(
        "{} ({})",
        kraut_core::current_platform(),
        kraut_core::current_target_triple().unwrap_or("unknown")
    );
    let pcolor = theme.provider_color(&state.provider_name);

    let info_rows: Vec<Vec<Span<'static>>> = vec![
        vec![],
        vec![
            Span::styled(
                format!("{} ", state.app_name),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("v{}", state.app_version),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
        ],
        vec![Span::styled(
            "One Rust binary for every coding model".to_string(),
            Style::default().fg(theme.fg_muted),
        )],
        vec![Span::styled(
            "────────────────────────────────────────────────".to_string(),
            Style::default().fg(theme.rule),
        )],
        vec![
            Span::styled("Platform   ", Style::default().fg(theme.fg_dim)),
            Span::styled(platform, Style::default().fg(theme.fg)),
        ],
        vec![
            Span::styled("Install    ", Style::default().fg(theme.fg_dim)),
            Span::styled(install_kind.to_string(), Style::default().fg(theme.fg)),
        ],
        vec![
            Span::styled("Signing    ", Style::default().fg(theme.fg_dim)),
            Span::styled(pqc_status, Style::default().fg(theme.success)),
        ],
        vec![
            Span::styled("SHA-384    ", Style::default().fg(theme.fg_dim)),
            Span::styled(sha_hi.to_string(), Style::default().fg(theme.code_fg)),
        ],
        vec![
            Span::styled("           ", Style::default().fg(theme.fg_dim)),
            Span::styled(sha_lo.to_string(), Style::default().fg(theme.code_fg)),
        ],
        vec![
            Span::styled("Model      ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                state.provider_name.clone(),
                Style::default().fg(pcolor).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(":{} ({})", state.model_name, state.effort),
                Style::default().fg(theme.fg),
            ),
        ],
        vec![
            Span::styled("Session    ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                state.session_id.clone(),
                Style::default().fg(theme.fg_muted),
            ),
        ],
        vec![
            Span::styled("Homepage   ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                "https://krautcode.app".to_string(),
                Style::default().fg(theme.info),
            ),
        ],
        vec![
            Span::styled("License    ", Style::default().fg(theme.fg_dim)),
            Span::styled(
                "MIT · #![forbid(unsafe_code)]".to_string(),
                Style::default().fg(theme.fg_muted),
            ),
        ],
    ];

    let art_rows = render_pixel_grid_rows(ABOUT_OURLADY_GRID, theme);
    let art_pad = " ".repeat(20);
    let row_count = art_rows.len().max(info_rows.len());
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(row_count + 2);
    lines.push(Line::from(""));
    for i in 0..row_count {
        let mut spans = vec![Span::raw("  ")];
        if let Some(ar) = art_rows.get(i) {
            spans.extend(ar.iter().cloned());
        } else {
            spans.push(Span::raw(art_pad.clone()));
        }
        spans.push(Span::raw("   "));
        if let Some(info) = info_rows.get(i) {
            spans.extend(info.iter().cloned());
        }
        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

#[allow(clippy::too_many_arguments)]
fn render_qr_pairing_modal(
    frame: &mut Frame,
    area: Rect,
    offer_text: &str,
    sas_code: &str,
    alpn: &str,
    qr_lines: &[String],
    status: &str,
    theme: &Theme,
) {
    let qr_w = qr_lines
        .first()
        .map(|l| l.chars().count())
        .unwrap_or(0)
        .min(64) as u16;
    let rect = centered_modal_rect(area, 82, 108, 86, 40);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Pair Device (iroh LAN · Direct)",
        "r regenerate · esc/q close",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.height < 4 || inner.width < 20 {
        return;
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(qr_w.saturating_add(2).min(inner.width)),
            Constraint::Min(18),
        ])
        .split(inner);

    if !qr_lines.is_empty() {
        let mut qr_render: Vec<Line<'static>> = Vec::with_capacity(qr_lines.len());
        let qr_style = Style::default()
            .fg(ratatui::style::Color::White)
            .bg(ratatui::style::Color::Black);
        for row in qr_lines {
            qr_render.push(Line::from(Span::styled(row.clone(), qr_style)));
        }
        frame.render_widget(Paragraph::new(qr_render), cols[0]);
    } else {
        frame.render_widget(
            Paragraph::new("QR unavailable\n(offer > 213 bytes)"),
            cols[0],
        );
    }

    lines.push(Line::from(vec![
        Span::styled("ALPN: ", Style::default().fg(theme.fg_dim)),
        Span::styled(
            alpn.to_string(),
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("SAS:  ", Style::default().fg(theme.fg_dim)),
        Span::styled(
            sas_code.to_string(),
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Offer (azrv2 / copy to phone):",
        Style::default().fg(theme.fg_dim),
    )));
    lines.push(Line::from(Span::styled(
        offer_text.to_string(),
        Style::default().fg(theme.fg_muted),
    )));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        status.to_string(),
        Style::default().fg(theme.accent_secondary),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), cols[1]);
}

/// 12. Reusable ListInspectorModal for `/mcp`, `/hooks`, `/memory`, `/skills`,
///     `/plugin`, `/tasks`, `/agents`, `/workflows`, `/providers`, `/status`, `/doctor`, `/changelog`.
#[allow(clippy::too_many_arguments)]
fn render_list_inspector(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    subtitle: Option<&str>,
    items: &[crate::tui_v2::view_model::KeyValueItem],
    filter: &str,
    selected: usize,
    scroll: usize,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let rect = centered_modal_rect(area, 82, 96, 76, 26);
    frame.render_widget(Clear, rect);
    let block = modal_block(title, "type to filter · ↑↓ scroll · esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 3 {
        return None;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(1)])
        .split(inner);

    let sub_hint = subtitle.unwrap_or("Filter items…");
    let header_line = Line::from(vec![
        Span::styled(" ⌕ ", Style::default().fg(theme.accent)),
        if filter.is_empty() {
            Span::styled(sub_hint.to_string(), Style::default().fg(theme.fg_dim))
        } else {
            Span::styled(filter.to_string(), Style::default().fg(theme.fg))
        },
    ]);
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![header_line, sep]), chunks[0]);

    let q = filter.trim().to_ascii_lowercase();
    let filtered: Vec<_> = items
        .iter()
        .filter(|it| {
            q.is_empty()
                || it.key.to_ascii_lowercase().contains(&q)
                || it.value.to_ascii_lowercase().contains(&q)
                || it
                    .detail
                    .as_deref()
                    .is_some_and(|d| d.to_ascii_lowercase().contains(&q))
        })
        .collect();

    let mut lines: Vec<Line<'static>> = Vec::new();
    let w = chunks[1].width as usize;

    if filtered.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No entries.",
            Style::default().fg(theme.fg_muted),
        )));
    } else {
        for (idx, it) in filtered.iter().enumerate() {
            let is_sel = idx == selected;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let (dot, dot_col) = status_dot(it.status, theme);
            let key_w = (w / 3).clamp(14, 30);
            let key_col = pad_or_truncate(&it.key, key_w);
            let val_max = w.saturating_sub(key_w + 6);
            let val_col = truncate_chars(&it.value, val_max);
            let used = 5 + key_col.chars().count() + val_col.chars().count();
            let tail = " ".repeat(w.saturating_sub(used));

            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default().fg(theme.accent).bg(bg),
                ),
                Span::styled(format!("{dot} "), Style::default().fg(dot_col).bg(bg)),
                Span::styled(
                    key_col,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(val_col, Style::default().fg(theme.fg_muted).bg(bg)),
                Span::styled(tail, Style::default().bg(bg)),
            ]));

            if let Some(detail) = &it.detail {
                let d_text = truncate_chars(detail, w.saturating_sub(7));
                lines.push(Line::from(vec![
                    Span::styled("     ", Style::default().bg(bg)),
                    Span::styled(d_text, Style::default().fg(theme.fg_dim).bg(bg)),
                ]));
            }
        }
    }

    let total_lines = lines.len();
    let vh = chunks[1].height as usize;
    let eff_scroll = scroll.min(total_lines.saturating_sub(vh));
    frame.render_widget(
        Paragraph::new(lines).scroll((eff_scroll as u16, 0)),
        chunks[1],
    );
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, chunks[1].y, rect.width, chunks[1].height),
        total_lines,
        vh,
        eff_scroll,
        theme,
    );

    let cursor_x =
        chunks[0].x + 3 + (filter.chars().count() as u16).min(chunks[0].width.saturating_sub(4));
    Some((cursor_x, chunks[0].y))
}

/// 13. PermissionPromptModal for approving/denying tool calls with optional diff preview.
fn render_permission_prompt(
    frame: &mut Frame,
    area: Rect,
    prompt: &PermissionPromptState,
    theme: &Theme,
) {
    let has_diff = !prompt.diff.is_empty();
    let max_h = if has_diff { 24 } else { 13 };
    let rect = centered_modal_rect(area, 82, 92, 68, max_h);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Permission Required",
        "[y] Allow once  ·  [a] Allow always for session  ·  [n/Esc] Deny",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  Tool: ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                prompt.tool_name.clone(),
                Style::default()
                    .fg(theme.warning)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                prompt.summary.clone(),
                Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
    ];

    if has_diff {
        let max_diff = inner.height.saturating_sub(9) as usize;
        for dl in prompt.diff.iter().take(max_diff.max(1)) {
            lines.push(styled_diff_line(dl, theme, "  "));
        }
        if prompt.diff.len() > max_diff && max_diff > 0 {
            lines.push(Line::from(Span::styled(
                format!("  … +{} more diff lines", prompt.diff.len() - max_diff),
                Style::default().fg(theme.fg_dim),
            )));
        }
        lines.push(Line::from(""));
    }

    let choices = [
        ("[y]", "Allow once", theme.success),
        ("[a]", "Allow always for session", theme.info),
        ("[n]", "Deny", theme.error),
    ];
    let mut choice_spans = vec![Span::raw("  ")];
    for (idx, (key, label, col)) in choices.iter().enumerate() {
        let is_sel = idx == prompt.selected;
        let style = if is_sel {
            Style::default()
                .fg(theme.selection_fg)
                .bg(*col)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(*col)
        };
        choice_spans.push(Span::styled(format!(" {key} {label} "), style));
        choice_spans.push(Span::raw("  "));
    }
    lines.push(Line::from(choice_spans));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

/// 14. BtwOverlay floating quick side-question card anchored above the prompt bar.
#[allow(clippy::too_many_arguments)]
fn render_btw_overlay(
    frame: &mut Frame,
    convo_area: Rect,
    hint_area: Rect,
    question: &str,
    answer: &str,
    streaming: bool,
    submitted: bool,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let w = hint_area.width.saturating_sub(4).clamp(28, 86);
    let max_h = convo_area.height.clamp(5, 12);
    let answer_lines = if answer.is_empty() {
        0
    } else {
        answer.lines().count().min(6)
    };
    let h = (4 + answer_lines as u16).min(max_h).max(5);
    let x = hint_area.x + 2;
    let y = hint_area.y.saturating_sub(h);
    let rect = Rect::new(x, y, w, h);

    frame.render_widget(Clear, rect);
    let title = if streaming {
        " /btw · thinking… "
    } else {
        " /btw "
    };
    let footer = if submitted && !streaming && !answer.trim().is_empty() {
        " f fork · b branch & switch · enter ask again · esc dismiss "
    } else if submitted {
        " enter ask again · esc dismiss "
    } else {
        " enter ask · esc cancel "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent_secondary))
        .style(Style::default().bg(theme.modal_bg))
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(Line::from(Span::styled(
            footer,
            Style::default().fg(theme.fg_dim),
        )));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut lines = vec![Line::from(vec![
        Span::styled("? ", Style::default().fg(theme.accent)),
        if question.is_empty() {
            Span::styled(
                "Ask a quick side question…",
                Style::default().fg(theme.fg_dim),
            )
        } else {
            Span::styled(question.to_string(), Style::default().fg(theme.fg))
        },
    ])];

    if !answer.is_empty() || streaming {
        lines.push(Line::from(Span::styled(
            "─".repeat(inner.width as usize),
            Style::default().fg(theme.rule),
        )));
        let mut md_lines = Vec::new();
        crate::tui_v2::render::render_markdown_wrapped(
            answer,
            theme,
            inner.width.saturating_sub(2) as usize,
            &mut md_lines,
        );
        for l in md_lines.into_iter().take(8) {
            lines.push(l);
        }
    }

    frame.render_widget(Paragraph::new(lines), inner);

    if !submitted {
        let cx = inner.x + 2 + (question.chars().count() as u16).min(inner.width.saturating_sub(3));
        Some((cx, inner.y))
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn render_api_error_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    kind: ApiErrorKind,
    provider: &str,
    message: &str,
    warnings: &[String],
    selected: usize,
    key_input: &str,
    entering_key: bool,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let extra_h = warnings.len().min(3) as u16;
    let rect = centered_modal_rect(area, 86, 80, 72, 23 + extra_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);

    let title = format!(" {} ({}) ", kind.title(), provider);
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(theme.error)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.error))
        .padding(Padding::new(2, 2, 1, 1))
        .style(Style::default().bg(theme.modal_bg).fg(theme.fg));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let max_w = inner.width.max(1) as usize;
    let clean_msg = kraut_core::format_api_error_one_line(provider, message);
    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(Span::styled(
        truncate_chars(&clean_msg, max_w),
        Style::default().fg(theme.fg_muted),
    )));
    for w in warnings.iter().take(3) {
        lines.push(Line::from(Span::styled(
            truncate_chars(&format!("⚠ {w}"), max_w),
            Style::default().fg(theme.warning),
        )));
    }
    lines.push(Line::from(""));

    if entering_key {
        let masked = "•".repeat(key_input.chars().count());
        let cursor_y = inner.y + lines.len() as u16 + 2;
        lines.push(Line::from(Span::styled(
            "Paste a new API token here — stored securely in your OS keyring:",
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("  ❯ ", Style::default().fg(theme.accent)),
            Span::styled(masked.clone(), Style::default().fg(theme.fg)),
        ]));
        lines.push(Line::from(""));
        if !key_input.trim().is_empty() {
            let preview = kraut_config::mask_key(key_input);
            if let Some(detected) = kraut_config::detect_provider_from_key(key_input) {
                let note = if detected != provider {
                    format!(
                        "Detected: {detected} ({preview}) — will save to '{detected}' & switch provider!"
                    )
                } else {
                    format!("Detected: {detected} ({preview}) — matches '{provider}'")
                };
                lines.push(Line::from(Span::styled(
                    truncate_chars(&note, max_w),
                    Style::default().fg(theme.success),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    format!("Will store {preview} for '{provider}' in OS keyring."),
                    Style::default().fg(theme.fg_muted),
                )));
            }
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled(
            " enter save to keyring · esc back",
            Style::default().fg(theme.fg_dim),
        )));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        let cx = inner.x + 4 + (masked.chars().count() as u16).min(inner.width.saturating_sub(5));
        return Some((cx, cursor_y.min(inner.y + inner.height.saturating_sub(1))));
    }

    let options = [
        (
            "1",
            "Paste new API token (auto-detects provider & saves to keyring)".to_string(),
            "e.g. sk-ant-... -> anthropic, sk-or-... -> openrouter, AIza... -> gemini",
        ),
        (
            "2",
            "Switch model / provider".to_string(),
            "e.g. venice:, ollama:, hf:, openrouter:",
        ),
        (
            "3",
            "Rate-limit / usage options".to_string(),
            "View session cost, tokens & quotas",
        ),
        (
            "4",
            "Manage keys (/keys) — active, stale & loose keys".to_string(),
            "Inspect keyring, spot plaintext keys on disk/env & prune stale tokens",
        ),
        (
            "5",
            "Open provider setup (/providers)".to_string(),
            "Env vars, privacy notes & keyring info",
        ),
        ("6", "Dismiss".to_string(), "Return to prompt"),
    ];

    let options_start_y = lines.len() as u16;
    for (i, (num, label, desc)) in options.iter().enumerate() {
        let is_sel = i == selected;
        let prefix = if is_sel { "❯ " } else { "  " };
        let fg = if is_sel { theme.accent } else { theme.fg };
        let style = if is_sel {
            Style::default().fg(fg).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(fg)
        };
        let row_y = inner.y + options_start_y + (i as u16) * 2;
        if row_y < inner.y + inner.height {
            state.push_click_region(inner.x, row_y, inner.width, 2, ClickTarget::ModalOption(i));
        }
        lines.push(Line::from(vec![
            Span::styled(format!("{prefix}[{num}] "), style),
            Span::styled(truncate_chars(label, max_w.saturating_sub(6)), style),
        ]));
        lines.push(Line::from(vec![
            Span::raw("      "),
            Span::styled(
                truncate_chars(desc, max_w.saturating_sub(6)),
                Style::default().fg(theme.fg_dim),
            ),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ↑/↓ or 1-6 select · enter/click confirm · esc dismiss",
        Style::default().fg(theme.fg_dim),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
    None
}

#[allow(clippy::too_many_arguments)]
fn render_search_payments_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    provider: &str,
    brave_key_status: &str,
    x402_enabled: bool,
    cdp_url: &str,
    rag_adapter_count: usize,
    selected: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 84, 78, 72, 24);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);

    let block = Block::default()
        .title(Span::styled(
            " Search & Agentic Payments (/search) ",
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.modal_border))
        .style(Style::default().bg(theme.modal_bg));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let max_w = inner.width.saturating_sub(2) as usize;
    let x402_str = if x402_enabled { "enabled" } else { "off" };
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(Span::styled(
            truncate_chars(
                &format!(
                    "Active: {provider}  ·  Brave key: {brave_key_status}  ·  x402: {x402_str}"
                ),
                max_w,
            ),
            Style::default().fg(theme.fg_muted),
        )),
        Line::from(Span::styled(
            truncate_chars(
                &format!("Chrome CDP: {cdp_url}  ·  RAG adapters: {rag_adapter_count} configured"),
                max_w,
            ),
            Style::default().fg(theme.fg_dim),
        )),
        Line::from(""),
    ];

    let options = [
        (
            "1",
            "brave",
            "Brave Search (default)",
            "API key from OS keyring / BRAVE_API_KEY, falls back cleanly if unset",
        ),
        (
            "2",
            "brave-x402",
            "Brave x402 (agentic payments)",
            "$0.005/query USDC on Base — no account or API key required",
        ),
        (
            "3",
            "cdp",
            "Local Chrome CDP",
            "Probe local DevTools endpoint (127.0.0.1:9222) + DDG fallback",
        ),
        (
            "4",
            "duckduckgo",
            "DuckDuckGo HTML (free fallback)",
            "Keyless, zero payment, zero setup",
        ),
        (
            "5",
            "key",
            "Paste Brave API key (store in OS keyring)",
            "Saved under service 'kraut-code', account 'brave'",
        ),
        ("6", "off", "Disable WebSearch", "Turn off web search tool"),
        (
            "7",
            "layered",
            "Layered multi-search (RAG + web)",
            "Combine configured search layers and custom RAG adapters",
        ),
    ];

    let options_start_y = lines.len() as u16;
    for (i, (num, id, label, desc)) in options.iter().enumerate() {
        let is_sel = i == selected;
        let is_active = *id == provider;
        let prefix = if is_sel { "❯ " } else { "  " };
        let badge = if is_active { " ●" } else { "" };
        let fg = if is_sel { theme.accent } else { theme.fg };
        let style = if is_sel {
            Style::default().fg(fg).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(fg)
        };
        let row_y = inner.y + options_start_y + (i as u16) * 2;
        if row_y < inner.y + inner.height {
            state.push_click_region(inner.x, row_y, inner.width, 2, ClickTarget::ModalOption(i));
        }
        lines.push(Line::from(vec![
            Span::styled(format!("{prefix}[{num}] "), style),
            Span::styled(format!("{label}{badge}"), style),
        ]));
        lines.push(Line::from(vec![
            Span::raw("      "),
            Span::styled((*desc).to_string(), Style::default().fg(theme.fg_dim)),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ↑/↓ or 1-7 select · enter/click save · esc close",
        Style::default().fg(theme.fg_dim),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

fn render_overview_modal(
    frame: &mut Frame,
    area: Rect,
    data: &OverviewData,
    scroll: usize,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 86, 94, 82, 30);
    frame.render_widget(Clear, rect);
    let block = modal_block("Overview (/overview)", "↑/↓ scroll · esc close", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let w = inner.width as usize;
    let section = |title: &'static str| {
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                title,
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    };
    let rule = || {
        Line::from(Span::styled(
            format!("  {}", "─".repeat(w.saturating_sub(4))),
            Style::default().fg(theme.rule),
        ))
    };

    let mut lines: Vec<Line<'static>> = vec![
        Line::from(""),
        section("Sessions & Archive Disk"),
        kv_line(
            "Total",
            &format!(
                "{} session(s) · {}",
                data.total_sessions, data.total_disk_label
            ),
            20,
            w,
            theme,
        ),
    ];
    if data.sessions_by_source.is_empty() {
        lines.push(Line::from(Span::styled(
            "    (no local sessions discovered)",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        for (src, count, size) in &data.sessions_by_source {
            lines.push(kv_line(
                &format!("  {src}"),
                &format!("{count} session(s) · {size}"),
                20,
                w,
                theme,
            ));
        }
    }

    lines.push(Line::from(""));
    lines.push(rule());
    lines.push(section("Spend & Retro Savings"));
    lines.push(kv_line(
        "Today / 7d",
        &format!("{}  ·  {}", data.today_spend, data.week_spend),
        20,
        w,
        theme,
    ));
    lines.push(kv_line(
        "Month / All-time",
        &format!(
            "{}  ·  {} ({} turn(s))",
            data.month_spend, data.all_time_spend, data.total_turns
        ),
        20,
        w,
        theme,
    ));
    lines.push(kv_line(
        "Retro Estimate",
        &format!(
            "{} potential savings ({} finding(s) across {} session(s))",
            data.retro_savings, data.retro_findings_count, data.retro_sessions_scanned
        ),
        20,
        w,
        theme,
    ));

    lines.push(Line::from(""));
    lines.push(rule());
    lines.push(section("Sandbox & Environment"));
    lines.push(kv_line(
        "Mode / Overlay",
        &format!("{}  ·  {}", data.sandbox_mode, data.sandbox_overlay),
        20,
        w,
        theme,
    ));
    lines.push(kv_line(
        "Secrets / Cache",
        &format!("{}  ·  {}", data.sandbox_secrets, data.sandbox_cache),
        20,
        w,
        theme,
    ));
    lines.push(kv_line(
        "Pending Needs",
        &format!(
            "{}  ·  mascot: {}",
            data.pending_access_needs,
            if data.mascot_enabled { "on" } else { "off" }
        ),
        20,
        w,
        theme,
    ));

    lines.push(Line::from(""));
    lines.push(rule());
    lines.push(section("Background & Frozen Agents"));
    if data.bg_agents.is_empty() {
        lines.push(kv_line("Background", "none", 20, w, theme));
    } else {
        for (id, status, detail) in &data.bg_agents {
            lines.push(kv_line(
                &format!("  bg:{id}"),
                &format!("{status} · {detail}"),
                20,
                w,
                theme,
            ));
        }
    }
    if data.frozen_snapshots.is_empty() {
        lines.push(kv_line("Frozen", "none", 20, w, theme));
    } else {
        for (id, label, count, when) in &data.frozen_snapshots {
            lines.push(kv_line(
                &format!("  frz:{id}"),
                &format!("{label} · {count} msg(s) · {when}"),
                20,
                w,
                theme,
            ));
        }
    }

    let total_lines = lines.len();
    let vh = inner.height as usize;
    let eff_scroll = scroll.min(total_lines.saturating_sub(vh));
    frame.render_widget(Paragraph::new(lines).scroll((eff_scroll as u16, 0)), inner);
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, inner.y, rect.width, inner.height),
        total_lines,
        vh,
        eff_scroll,
        theme,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_archive_modal(
    frame: &mut Frame,
    area: Rect,
    rows: &[ArchiveRow],
    selected: usize,
    scroll: usize,
    date_from: &str,
    date_to: &str,
    editing_date: Option<u8>,
    progress: Option<(usize, usize, &str)>,
    status: Option<&str>,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 92, 84, 88, 26);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Session Archive & Disk Usage (/archive · oldest first)",
        "↑/↓ nav · space toggle · a all · f/t dates · c clear · enter archive · esc close",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 || inner.width < 12 {
        return;
    }
    let max_w = inner.width.saturating_sub(2) as usize;
    let visible: Vec<&ArchiveRow> = rows
        .iter()
        .filter(|r| {
            (date_from.is_empty() || r.modified_date.as_str() >= date_from)
                && (date_to.is_empty() || r.modified_date.as_str() <= date_to)
        })
        .collect();
    let total_bytes: u64 = visible.iter().map(|r| r.size_bytes).sum();
    let sel_count = visible.iter().filter(|r| r.selected_for_archive).count();
    let sel_bytes: u64 = visible
        .iter()
        .filter(|r| r.selected_for_archive)
        .map(|r| r.size_bytes)
        .sum();
    let summary = format!(
        "{}/{} session(s) · total {} · selected {sel_count} ({}) · oldest first",
        visible.len(),
        rows.len(),
        kraut_core::format_bytes(total_bytes),
        kraut_core::format_bytes(sel_bytes),
    );
    let from_disp = if date_from.is_empty() {
        "YYYY-MM-DD"
    } else {
        date_from
    };
    let to_disp = if date_to.is_empty() {
        "YYYY-MM-DD"
    } else {
        date_to
    };
    let from_style = if editing_date == Some(0) {
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    } else {
        Style::default().fg(theme.fg)
    };
    let to_style = if editing_date == Some(1) {
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    } else {
        Style::default().fg(theme.fg)
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(u16::from(progress.is_some())),
            Constraint::Length(u16::from(status.is_some())),
        ])
        .split(inner);
    let header_area = chunks[0];
    let list_area = chunks[1];
    let gauge_area = chunks[2];
    let status_area = chunks[3];

    let header_lines = vec![
        Line::from(Span::styled(
            truncate_chars(&summary, max_w),
            Style::default().fg(theme.fg_muted),
        )),
        Line::from(vec![
            Span::styled("From: ", Style::default().fg(theme.fg_dim)),
            Span::styled(format!("[{from_disp}]"), from_style),
            Span::styled("   To: ", Style::default().fg(theme.fg_dim)),
            Span::styled(format!("[{to_disp}]"), to_style),
            Span::styled("   (f/t edit · c clear)", Style::default().fg(theme.fg_dim)),
        ]),
        Line::from(Span::styled(
            "─".repeat(header_area.width as usize),
            Style::default().fg(theme.rule),
        )),
    ];
    frame.render_widget(Paragraph::new(header_lines), header_area);

    let visible_rows = list_area.height as usize;
    let total_visible = visible.len();
    let eff_scroll = scroll.min(total_visible.saturating_sub(visible_rows));
    let mut list_lines: Vec<Line<'static>> = Vec::new();
    if visible.is_empty() {
        list_lines.push(Line::from(Span::styled(
            "  No sessions match the current date range.",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        for (i, row) in visible
            .iter()
            .enumerate()
            .skip(eff_scroll)
            .take(visible_rows)
        {
            let is_cur = i == selected;
            let cursor = if is_cur { "❯" } else { " " };
            let check = if row.selected_for_archive {
                "[x]"
            } else {
                "[ ]"
            };
            let src_color = theme.provider_color(&row.source_label);
            let date_part = format!("{}  ", row.modified_date);
            let size_part = format!("{:>8} {:>3}%  ", row.size_label, row.pct_share);
            let src_part = format!("● {:<11} ", row.source_label);
            let title_budget = max_w.saturating_sub(
                7 + date_part.chars().count()
                    + size_part.chars().count()
                    + src_part.chars().count(),
            );
            let fg = if is_cur {
                theme.accent
            } else if row.selected_for_archive {
                theme.fg
            } else {
                theme.fg_muted
            };
            let style = if is_cur {
                Style::default().fg(fg).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(fg)
            };
            list_lines.push(Line::from(vec![
                Span::styled(format!("{cursor} {check} "), style),
                Span::styled(date_part, Style::default().fg(theme.fg_dim)),
                Span::styled(size_part, Style::default().fg(theme.accent_secondary)),
                Span::styled(
                    src_part,
                    Style::default().fg(src_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(truncate_chars(&row.title, title_budget), style),
            ]));
        }
    }
    frame.render_widget(Paragraph::new(list_lines), list_area);
    render_vertical_scrollbar(
        frame,
        Rect::new(rect.x, list_area.y, rect.width, list_area.height),
        total_visible,
        visible_rows,
        eff_scroll,
        theme,
    );

    if let Some((done, total, detail)) = progress
        && gauge_area.height > 0
        && gauge_area.width > 0
    {
        let ratio = if total == 0 {
            1.0
        } else {
            (done as f64 / total as f64).clamp(0.0, 1.0)
        };
        let ratio = if ratio.is_finite() { ratio } else { 0.0 };
        let pct = (ratio * 100.0).round().clamp(0.0, 100.0) as u16;
        let label = if detail.is_empty() {
            format!("{pct:>3}% ({done}/{total})")
        } else {
            format!("{pct:>3}% ({done}/{total}) · {detail}")
        };
        let gauge = Gauge::default()
            .use_unicode(true)
            .ratio(ratio)
            .gauge_style(Style::default().fg(theme.accent).bg(theme.selection_bg))
            .label(Span::styled(
                truncate_chars(&label, gauge_area.width as usize),
                Style::default().fg(theme.fg),
            ));
        frame.render_widget(gauge, gauge_area);
    }

    if let Some(msg) = status
        && status_area.height > 0
    {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_chars(msg, max_w),
                Style::default().fg(theme.success),
            ))),
            status_area,
        );
    }
}

fn render_kev_opt_in_modal(
    frame: &mut Frame,
    area: Rect,
    selected: usize,
    status: Option<&str>,
    theme: &Theme,
) {
    let rect = centered_modal_rect(area, 82, 72, 68, 19);
    frame.render_widget(Clear, rect);
    let block = modal_block(
        "Optional Local Decision Model (Kev-0.6B)",
        "↑/↓ or 1-3 select · enter confirm · esc later",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let max_w = inner.width.saturating_sub(2) as usize;
    let mut lines = vec![
        Line::from(Span::styled(
            truncate_chars(
                "You selected `--model auto`. Kraut can optionally download Kev-0.6B (383 MB q4,",
                max_w,
            ),
            Style::default().fg(theme.fg),
        )),
        Line::from(Span::styled(
            truncate_chars(
                "Apache-2.0, pinned SHA-256) in the background for faster local task routing.",
                max_w,
            ),
            Style::default().fg(theme.fg_muted),
        )),
        Line::from(Span::styled(
            truncate_chars(
                "Deterministic security rules and your .jsonl retro profile always work offline.",
                max_w,
            ),
            Style::default().fg(theme.fg_dim),
        )),
        Line::from(""),
    ];

    let options = [
        (
            "1",
            "Download Kev-0.6B in background (~383 MB)",
            "Saves to ~/.kraut/runtime/kev/ and remembers opt-in",
        ),
        (
            "2",
            "Keep heuristic + .jsonl routing only",
            "Do not download and do not ask again",
        ),
        ("3", "Ask me later", "Close for this session only"),
    ];
    for (i, (num, label, desc)) in options.iter().enumerate() {
        let is_sel = i == selected;
        let prefix = if is_sel { "❯ " } else { "  " };
        let fg = if is_sel { theme.accent } else { theme.fg };
        let style = if is_sel {
            Style::default().fg(fg).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(fg)
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{prefix}[{num}] "), style),
            Span::styled((*label).to_string(), style),
        ]));
        lines.push(Line::from(vec![
            Span::raw("      "),
            Span::styled((*desc).to_string(), Style::default().fg(theme.fg_dim)),
        ]));
    }
    if let Some(msg) = status {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            truncate_chars(msg, max_w),
            Style::default().fg(theme.success),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

#[allow(clippy::too_many_arguments)]
fn render_sandbox_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    tab: SandboxModalTab,
    selected: usize,
    policy: &SandboxPolicy,
    editing: Option<(usize, &str)>,
    needs: &[AccessNeed],
    overlay_files: &[String],
    theme: &Theme,
) -> Option<(u16, u16)> {
    let rect = centered_modal_rect(area, 88, 96, 82, 26);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let hint = if editing.is_some() {
        "Enter save field · Esc cancel edit"
    } else {
        "Tab tab · ↑↓ sel · Space/Enter edit · a/d need · s save · Esc close"
    };
    let block = modal_block("Sandbox [P]ermissions", hint, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 5 || inner.width < 16 {
        return None;
    }

    let edit_h = if editing.is_some() { 2 } else { 0 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(edit_h),
        ])
        .split(inner);

    let pending_count = needs.iter().filter(|n| n.allowed.is_none()).count();
    let mut tab_spans = vec![Span::raw("  ")];
    let mut tab_x = chunks[0].x + 2;
    for (i, t) in SandboxModalTab::ALL.iter().enumerate() {
        if i > 0 {
            tab_spans.push(Span::styled("  │  ", Style::default().fg(theme.rule)));
            tab_x += 5;
        }
        let label = match t {
            SandboxModalTab::Policy => "Policy".to_string(),
            SandboxModalTab::Needs => format!("Detected Needs ({pending_count})"),
            SandboxModalTab::Overlay => format!("Overlay ({})", overlay_files.len()),
        };
        let label_len = label.chars().count() as u16;
        let st = if *t == tab {
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(theme.fg_muted)
        };
        tab_spans.push(Span::styled(label, st));
        state.push_click_region(tab_x, chunks[0].y, label_len, 1, ClickTarget::ModalTab(i));
        tab_x += label_len;
    }
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![Line::from(tab_spans), sep]), chunks[0]);

    let w = chunks[1].width as usize;
    let body_h = chunks[1].height as usize;
    let mut body_lines: Vec<Line<'static>> = Vec::new();
    let fields = sandbox_field_rows(policy);
    let detected_secrets_stores = state.detected_secrets_stores.clone();

    match tab {
        SandboxModalTab::Policy => {
            let backend = kraut_core::detect_backend().label();
            let header = if selected == SANDBOX_ROW_SECRETS_STORE {
                if detected_secrets_stores.is_empty() {
                    "  Secrets store: none detected locally · Enter to type name or 'off'"
                        .to_string()
                } else {
                    format!(
                        "  Detected stores: {} · Enter to edit ('off' disables)",
                        detected_secrets_stores.join(", ")
                    )
                }
            } else {
                format!(
                    "  Mode: {} · Backend: {backend} · m cycle mode",
                    policy.mode.as_str()
                )
            };
            body_lines.push(Line::from(Span::styled(
                truncate_chars(&header, w),
                Style::default().fg(theme.fg_muted),
            )));
            let list_h = body_h.saturating_sub(1).max(1);
            let scroll = if fields.len() <= list_h {
                0
            } else {
                selected
                    .saturating_add(1)
                    .saturating_sub(list_h)
                    .min(fields.len().saturating_sub(list_h))
            };
            let label_w = 24usize.min(w.saturating_sub(14));
            let val_max = w.saturating_sub(label_w + 8);
            for (offset, (idx, (label, val, is_toggle))) in fields
                .iter()
                .enumerate()
                .skip(scroll)
                .take(list_h)
                .enumerate()
            {
                let is_sel = idx == selected;
                let bg = if is_sel {
                    theme.selection_bg
                } else {
                    theme.modal_bg
                };
                let l_col = pad_or_truncate(label, label_w);
                let v_col = truncate_chars(val, val_max);
                let used = 3 + l_col.chars().count() + 2 + v_col.chars().count();
                let tail = " ".repeat(w.saturating_sub(used));
                let val_fg = if *is_toggle && (val == "on" || val == "AnyPublic") {
                    theme.success
                } else if val == "Off" || val == "off" {
                    theme.warning
                } else {
                    theme.fg
                };
                body_lines.push(Line::from(vec![
                    Span::styled(
                        if is_sel { " ❯ " } else { "   " },
                        Style::default().fg(theme.accent).bg(bg),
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
                    Span::styled(v_col, Style::default().fg(val_fg).bg(bg)),
                    Span::styled(tail, Style::default().bg(bg)),
                ]));
                state.push_click_region(
                    chunks[1].x,
                    chunks[1].y + 1 + offset as u16,
                    chunks[1].width,
                    1,
                    ClickTarget::ModalOption(idx),
                );
            }
        }
        SandboxModalTab::Needs => {
            if needs.is_empty() {
                body_lines.push(Line::from(""));
                body_lines.push(Line::from(Span::styled(
                    "  No blocked or pending access needs recorded.",
                    Style::default().fg(theme.fg_muted),
                )));
            } else {
                let list_h = body_h.max(1);
                let scroll = if needs.len() <= list_h {
                    0
                } else {
                    selected
                        .saturating_add(1)
                        .saturating_sub(list_h)
                        .min(needs.len().saturating_sub(list_h))
                };
                for (offset, (idx, need)) in needs
                    .iter()
                    .enumerate()
                    .skip(scroll)
                    .take(list_h)
                    .enumerate()
                {
                    let is_sel = idx == selected;
                    let bg = if is_sel {
                        theme.selection_bg
                    } else {
                        theme.modal_bg
                    };
                    let (st_text, st_fg) = match need.allowed {
                        None => ("pending", theme.warning),
                        Some(true) => ("allowed", theme.success),
                        Some(false) => ("denied ", theme.error),
                    };
                    let kind_col = pad_or_truncate(need.kind.label(), 11);
                    let meta = format!(" x{} ({})", need.count, need.source);
                    let btns = " [a] [d] ";
                    let target_max =
                        w.saturating_sub(3 + 9 + 12 + meta.chars().count() + btns.len());
                    let target_col = truncate_chars(&need.target, target_max);
                    let used = 3
                        + st_text.chars().count()
                        + 2
                        + kind_col.chars().count()
                        + 1
                        + target_col.chars().count()
                        + meta.chars().count()
                        + btns.len();
                    let tail = " ".repeat(w.saturating_sub(used));
                    let row_y = chunks[1].y + offset as u16;
                    body_lines.push(Line::from(vec![
                        Span::styled(
                            if is_sel { " ❯ " } else { "   " },
                            Style::default().fg(theme.accent).bg(bg),
                        ),
                        Span::styled(
                            st_text,
                            Style::default()
                                .fg(st_fg)
                                .bg(bg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled("  ", Style::default().bg(bg)),
                        Span::styled(kind_col, Style::default().fg(theme.accent_secondary).bg(bg)),
                        Span::styled(" ", Style::default().bg(bg)),
                        Span::styled(
                            target_col,
                            Style::default()
                                .fg(if is_sel { theme.selection_fg } else { theme.fg })
                                .bg(bg),
                        ),
                        Span::styled(meta, Style::default().fg(theme.fg_dim).bg(bg)),
                        Span::styled(tail, Style::default().bg(bg)),
                        Span::styled(" [a]", Style::default().fg(theme.success).bg(bg)),
                        Span::styled(" [d] ", Style::default().fg(theme.error).bg(bg)),
                    ]));
                    state.push_click_region(
                        chunks[1].x,
                        row_y,
                        chunks[1].width,
                        1,
                        ClickTarget::ModalOption(idx),
                    );
                    if chunks[1].width >= 10 {
                        let deny_x = chunks[1].x + chunks[1].width.saturating_sub(4);
                        let allow_x = chunks[1].x + chunks[1].width.saturating_sub(8);
                        state.push_click_region(
                            allow_x,
                            row_y,
                            3,
                            1,
                            ClickTarget::SandboxNeedAction { idx, allow: true },
                        );
                        state.push_click_region(
                            deny_x,
                            row_y,
                            3,
                            1,
                            ClickTarget::SandboxNeedAction { idx, allow: false },
                        );
                    }
                }
            }
        }
        SandboxModalTab::Overlay => {
            body_lines.push(Line::from(Span::styled(
                format!(
                    "  Overlay CWD writes: {}",
                    if policy.overlay_cwd { "on" } else { "off" }
                ),
                Style::default().fg(theme.fg_muted),
            )));
            if overlay_files.is_empty() {
                body_lines.push(Line::from(""));
                body_lines.push(Line::from(Span::styled(
                    "  No modified overlay files recorded yet.",
                    Style::default().fg(theme.fg_dim),
                )));
            } else {
                let list_h = body_h.saturating_sub(1).max(1);
                let scroll = if overlay_files.len() <= list_h {
                    0
                } else {
                    selected
                        .saturating_add(1)
                        .saturating_sub(list_h)
                        .min(overlay_files.len().saturating_sub(list_h))
                };
                for (idx, file) in overlay_files.iter().enumerate().skip(scroll).take(list_h) {
                    let is_sel = idx == selected;
                    let bg = if is_sel {
                        theme.selection_bg
                    } else {
                        theme.modal_bg
                    };
                    let f_col = truncate_chars(file, w.saturating_sub(4));
                    let used = 3 + f_col.chars().count();
                    let tail = " ".repeat(w.saturating_sub(used));
                    body_lines.push(Line::from(vec![
                        Span::styled(
                            if is_sel { " ❯ " } else { "   " },
                            Style::default().fg(theme.accent).bg(bg),
                        ),
                        Span::styled(
                            f_col,
                            Style::default()
                                .fg(if is_sel { theme.selection_fg } else { theme.fg })
                                .bg(bg),
                        ),
                        Span::styled(tail, Style::default().bg(bg)),
                    ]));
                }
            }
        }
    }
    frame.render_widget(Paragraph::new(body_lines), chunks[1]);

    if let Some((row, buf)) = editing {
        let label = fields.get(row).map(|(l, _, _)| *l).unwrap_or("value");
        let stores_hint;
        let hint_suffix = match row {
            SANDBOX_ROW_SECRETS_STORE => {
                if detected_secrets_stores.is_empty() {
                    "  (off | store name)"
                } else {
                    stores_hint =
                        format!("  (off | detected: {})", detected_secrets_stores.join(", "));
                    stores_hint.as_str()
                }
            }
            SANDBOX_ROW_CACHE_URL => "  (off | https://cache.azlin.io | URL)",
            _ => "",
        };
        let prefix = format!(" Edit {label}: ");
        let avail_after_prefix =
            (chunks[2].width as usize).saturating_sub(prefix.chars().count() + 1);
        let hint_shown = if !hint_suffix.is_empty()
            && buf.chars().count() + hint_suffix.chars().count() <= avail_after_prefix
        {
            hint_suffix
        } else {
            ""
        };
        let shown_w = avail_after_prefix.saturating_sub(hint_shown.chars().count());
        let tail_buf: String = if buf.chars().count() > shown_w && shown_w > 0 {
            let skip = buf.chars().count() - shown_w;
            buf.chars().skip(skip).collect()
        } else {
            buf.to_string()
        };
        let rule = Line::from(Span::styled(
            "─".repeat(chunks[2].width as usize),
            Style::default().fg(theme.rule),
        ));
        let mut edit_spans = vec![
            Span::styled(
                prefix.clone(),
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(tail_buf.clone(), Style::default().fg(theme.fg)),
        ];
        if !hint_shown.is_empty() {
            edit_spans.push(Span::styled(
                hint_shown.to_string(),
                Style::default().fg(theme.fg_dim),
            ));
        }
        let edit_line = Line::from(edit_spans);
        frame.render_widget(Paragraph::new(vec![rule, edit_line]), chunks[2]);
        let cursor_x = chunks[2].x + (prefix.chars().count() + tail_buf.chars().count()) as u16;
        let clamped_x = cursor_x.min(chunks[2].x + chunks[2].width.saturating_sub(1));
        return Some((clamped_x, chunks[2].y + 1));
    }

    None
}

fn render_run_network_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    target: &str,
    options: &[String],
    selected: usize,
    theme: &Theme,
) {
    let desired_h = (options.len() as u16).clamp(3, 10).saturating_add(5);
    let rect = bottom_half_popover_rect(area, desired_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let block = half_popover_block(
        "Select azci Network",
        "↑/↓/hover select · Enter/click run · Esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 3 || inner.width < 12 {
        return;
    }

    let w = inner.width as usize;
    let mut lines = vec![
        Line::from(vec![
            Span::styled("  Target: ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                truncate_chars(target, w.saturating_sub(12)),
                Style::default()
                    .fg(theme.accent_secondary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
    ];

    if options.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No azci networks available.",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        let list_h = (inner.height as usize).saturating_sub(2).max(1);
        let scroll = if options.len() <= list_h {
            0
        } else {
            selected
                .saturating_add(1)
                .saturating_sub(list_h)
                .min(options.len().saturating_sub(list_h))
        };
        for (offset, (idx, opt)) in options
            .iter()
            .enumerate()
            .skip(scroll)
            .take(list_h)
            .enumerate()
        {
            let is_sel = idx == selected;
            let bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let o_col = truncate_chars(opt, w.saturating_sub(5));
            let used = 3 + o_col.chars().count();
            let tail = " ".repeat(w.saturating_sub(used));
            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default()
                        .fg(theme.accent)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    o_col,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(bg)
                        .add_modifier(if is_sel {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(tail, Style::default().bg(bg)),
            ]));
            state.push_click_region(
                inner.x,
                inner.y + 2 + offset as u16,
                inner.width,
                1,
                ClickTarget::ModalOption(idx),
            );
        }
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

#[allow(clippy::too_many_arguments)]
fn render_azci_action_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    kind: AzciActionKind,
    message: &str,
    url: Option<&str>,
    options: &[String],
    selected: usize,
    retry_target: &str,
    theme: &Theme,
) {
    let desired_h = (options.len() as u16).clamp(3, 8).saturating_add(7);
    let rect = bottom_half_popover_rect(area, desired_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let (title, accent) = match kind {
        AzciActionKind::PaymentRequired => ("azci Payment Required", theme.warning),
        AzciActionKind::NoRunners => ("No Online azci Runners", theme.error),
        AzciActionKind::VaultRequired => ("Secrets Store Required", theme.accent_secondary),
    };
    let block = half_popover_block(
        title,
        "↑/↓/hover select · Enter/click choose · Esc cancel",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 || inner.width < 16 {
        return;
    }

    let w = inner.width as usize;
    let body_w = w.saturating_sub(4).max(1);
    let msg_lines = (message.chars().count() + 2).div_ceil(body_w).clamp(1, 3);
    let url_lines = usize::from(url.is_some());
    let target_lines = usize::from(!retry_target.trim().is_empty());
    let needed_top = (msg_lines + url_lines + target_lines + 1)
        .min((inner.height as usize).saturating_sub(options.len().min(3)));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(needed_top as u16), Constraint::Min(1)])
        .split(inner);

    let mut top_lines: Vec<Line<'static>> = vec![Line::from(Span::styled(
        format!("  {message}"),
        Style::default().fg(theme.fg),
    ))];
    if let Some(u) = url {
        top_lines.push(Line::from(vec![
            Span::styled("  URL: ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                truncate_chars(u, w.saturating_sub(8)),
                Style::default()
                    .fg(accent)
                    .add_modifier(Modifier::UNDERLINED),
            ),
        ]));
    }
    if !retry_target.trim().is_empty() {
        top_lines.push(Line::from(vec![
            Span::styled("  Target: ", Style::default().fg(theme.fg_muted)),
            Span::styled(
                truncate_chars(retry_target, w.saturating_sub(11)),
                Style::default().fg(theme.fg_dim),
            ),
        ]));
    }
    frame.render_widget(
        Paragraph::new(top_lines).wrap(Wrap { trim: false }),
        chunks[0],
    );

    let mut opt_lines: Vec<Line<'static>> = Vec::with_capacity(options.len());
    let list_h = chunks[1].height as usize;
    let scroll = if options.len() <= list_h {
        0
    } else {
        selected
            .saturating_add(1)
            .saturating_sub(list_h)
            .min(options.len().saturating_sub(list_h))
    };
    for (offset, (idx, opt)) in options
        .iter()
        .enumerate()
        .skip(scroll)
        .take(list_h.max(1))
        .enumerate()
    {
        let is_sel = idx == selected;
        let bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };
        let o_col = truncate_chars(opt, w.saturating_sub(5));
        let used = 3 + o_col.chars().count();
        let tail = " ".repeat(w.saturating_sub(used));
        opt_lines.push(Line::from(vec![
            Span::styled(
                if is_sel { " ❯ " } else { "   " },
                Style::default()
                    .fg(accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                o_col,
                Style::default()
                    .fg(if is_sel { theme.selection_fg } else { theme.fg })
                    .bg(bg)
                    .add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
        state.push_click_region(
            chunks[1].x,
            chunks[1].y + offset as u16,
            chunks[1].width,
            1,
            ClickTarget::ModalOption(idx),
        );
    }
    frame.render_widget(Paragraph::new(opt_lines), chunks[1]);
}

fn render_background_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    bg: &BackgroundModalState,
    theme: &Theme,
) {
    let desired_h = (bg.items.len() as u16)
        .clamp(4, 12)
        .saturating_add(5)
        .min((area.height * 3 / 5).max(8));
    let rect = bottom_half_popover_rect(area, desired_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let block = half_popover_block(
        "Background Shells & Subagents",
        "↑/↓/hover nav · p pause · m effort · x stop · Enter resume · -/+ max · Esc close",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 || inner.width < 20 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let running_count = bg.items.iter().filter(|i| i.status == "running").count();
    let paused_count = bg
        .items
        .iter()
        .filter(|i| matches!(i.status.as_str(), "paused" | "frozen"))
        .count();
    let prefix_hdr = format!(
        "  {running_count} running · {paused_count} paused/frozen   │   max concurrent subagents: "
    );
    let max_str = format!(" {} ", bg.max_concurrent);
    let hdr_line = Line::from(vec![
        Span::styled(prefix_hdr.clone(), Style::default().fg(theme.fg_muted)),
        Span::styled("[-]", Style::default().fg(theme.info)),
        Span::styled(
            max_str.clone(),
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ),
        Span::styled("[+]", Style::default().fg(theme.info)),
    ]);
    let sep = Line::from(Span::styled(
        "─".repeat(chunks[0].width as usize),
        Style::default().fg(theme.rule),
    ));
    frame.render_widget(Paragraph::new(vec![hdr_line, sep]), chunks[0]);
    let minus_x = chunks[0].x + prefix_hdr.chars().count() as u16;
    let plus_x = minus_x + 3 + max_str.chars().count() as u16;
    state.push_click_region(
        minus_x,
        chunks[0].y,
        3,
        1,
        ClickTarget::BackgroundConcurrencyDelta(-1),
    );
    state.push_click_region(
        plus_x,
        chunks[0].y,
        3,
        1,
        ClickTarget::BackgroundConcurrencyDelta(1),
    );

    let w = chunks[1].width as usize;
    let list_h = chunks[1].height as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    if bg.items.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  No background shells or frozen subagents.",
            Style::default().fg(theme.fg_muted),
        )));
        lines.push(Line::from(Span::styled(
            "  Launch one with `/bg <prompt>` or `kraut --bg <prompt>`.",
            Style::default().fg(theme.fg_dim),
        )));
    } else {
        for (offset, (idx, item)) in bg
            .items
            .iter()
            .enumerate()
            .skip(bg.scroll)
            .take(list_h.max(1))
            .enumerate()
        {
            let is_sel = idx == bg.selected;
            let row_bg = if is_sel {
                theme.selection_bg
            } else {
                theme.modal_bg
            };
            let (dot, dot_fg) = match item.status.as_str() {
                "running" => ("●", theme.success),
                "paused" | "frozen" => ("●", theme.error),
                "stopped" => ("○", theme.warning),
                _ => ("○", theme.fg_dim),
            };
            let indent = if item.depth > 0 {
                format!("{}└ ", "  ".repeat(item.depth.min(4) - 1))
            } else {
                String::new()
            };
            let model_effort = format!("{} / {}", item.model, item.effort);
            let right_meta = format!(" {} · {} ", model_effort, item.elapsed);
            let status_tag = format!(" [{}] ", item.status);
            let avail_label = w.saturating_sub(
                3 + indent.chars().count()
                    + 2
                    + status_tag.chars().count()
                    + right_meta.chars().count()
                    + 2,
            );
            let lbl = truncate_chars(&item.label, avail_label.max(8));
            let used = 3
                + indent.chars().count()
                + 2
                + lbl.chars().count()
                + status_tag.chars().count()
                + right_meta.chars().count();
            let tail = " ".repeat(w.saturating_sub(used));
            let row_y = chunks[1].y + offset as u16;
            lines.push(Line::from(vec![
                Span::styled(
                    if is_sel { " ❯ " } else { "   " },
                    Style::default().fg(theme.accent).bg(row_bg),
                ),
                Span::styled(indent, Style::default().fg(theme.rule).bg(row_bg)),
                Span::styled(format!("{dot} "), Style::default().fg(dot_fg).bg(row_bg)),
                Span::styled(
                    lbl,
                    Style::default()
                        .fg(if is_sel { theme.selection_fg } else { theme.fg })
                        .bg(row_bg)
                        .add_modifier(if is_sel {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(status_tag, Style::default().fg(dot_fg).bg(row_bg)),
                Span::styled(tail, Style::default().bg(row_bg)),
                Span::styled(
                    right_meta,
                    Style::default()
                        .fg(if is_sel { theme.info } else { theme.fg_dim })
                        .bg(row_bg),
                ),
            ]));
            state.push_click_region(
                chunks[1].x,
                row_y,
                chunks[1].width,
                1,
                ClickTarget::ModalOption(idx),
            );
        }
    }
    frame.render_widget(Paragraph::new(lines), chunks[1]);

    // Bottom clickable action bar for the selected item
    let mut act_spans = vec![Span::raw("  ")];
    let mut ax = chunks[2].x + 2;
    let buttons = [
        ("[p pause]", BackgroundActionKind::Pause, theme.warning),
        ("[m effort]", BackgroundActionKind::SwitchModel, theme.info),
        ("[x stop]", BackgroundActionKind::Stop, theme.error),
        ("[↵ resume]", BackgroundActionKind::Resume, theme.success),
    ];
    for (i, (label, kind, color)) in buttons.iter().enumerate() {
        if i > 0 {
            act_spans.push(Span::raw("  "));
            ax += 2;
        }
        let blen = label.chars().count() as u16;
        let st = if bg.items.is_empty() {
            Style::default().fg(theme.fg_dim)
        } else {
            Style::default().fg(*color).add_modifier(Modifier::BOLD)
        };
        act_spans.push(Span::styled(*label, st));
        if !bg.items.is_empty() {
            state.push_click_region(
                ax,
                chunks[2].y,
                blen,
                1,
                ClickTarget::BackgroundAction {
                    idx: bg.selected,
                    action: *kind,
                },
            );
        }
        ax += blen;
    }
    frame.render_widget(Paragraph::new(Line::from(act_spans)), chunks[2]);
}

/// Bottom-anchored half-popover confirming exit when background shells/subagents are still running.
fn render_exit_confirm_modal(
    frame: &mut Frame,
    area: Rect,
    state: &mut TuiState,
    items: &[crate::tui_v2::view_model::BackgroundItem],
    selected: usize,
    theme: &Theme,
) {
    let max_shown = 5usize;
    let shown_items = items.len().min(max_shown);
    let extra_more = usize::from(items.len() > max_shown);
    let desired_h = (shown_items + extra_more + 9) as u16;
    let rect = bottom_half_popover_rect(area, desired_h);
    state.modal_rect = Some((rect.x, rect.y, rect.width, rect.height));
    frame.render_widget(Clear, rect);
    let block = half_popover_block(
        "",
        "↑/↓/hover or 1-3 select · enter/click confirm · esc stay",
        theme,
    );
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height < 4 || inner.width < 16 {
        return;
    }

    let w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = vec![
        Line::from(Span::styled(
            "  Background work is running",
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            "  The following will stop when you exit:",
            Style::default().fg(theme.fg_muted),
        )),
        Line::from(""),
    ];

    for item in items.iter().take(max_shown) {
        let kind = if item.is_bg_process { "shell" } else { "agent" };
        let prefix = format!("    {kind} · ");
        let avail = w.saturating_sub(prefix.chars().count() + 1);
        let summary = truncate_chars(&item.label, avail.max(8));
        lines.push(Line::from(vec![
            Span::styled(prefix, Style::default().fg(theme.fg_dim)),
            Span::styled(summary, Style::default().fg(theme.fg_muted)),
        ]));
    }
    if items.len() > max_shown {
        lines.push(Line::from(Span::styled(
            format!("    … and {} more", items.len() - max_shown),
            Style::default().fg(theme.fg_dim),
        )));
    }
    lines.push(Line::from(""));

    let choices = [
        "1. Exit and stop tasks",
        "2. Move to background and exit",
        "3. Stay",
    ];
    let opt_start_y = inner.y + lines.len() as u16;
    for (idx, label) in choices.iter().enumerate() {
        let is_sel = idx == selected;
        let bg = if is_sel {
            theme.selection_bg
        } else {
            theme.modal_bg
        };
        let fg = if is_sel { theme.selection_fg } else { theme.fg };
        let prefix = if is_sel { "  ❯ " } else { "    " };
        let used = prefix.chars().count() + label.chars().count();
        let tail = " ".repeat(w.saturating_sub(used));
        lines.push(Line::from(vec![
            Span::styled(
                prefix,
                Style::default()
                    .fg(theme.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                (*label).to_string(),
                Style::default().fg(fg).bg(bg).add_modifier(if is_sel {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
            ),
            Span::styled(tail, Style::default().bg(bg)),
        ]));
        let row_y = opt_start_y + idx as u16;
        if row_y < inner.y + inner.height {
            state.push_click_region(
                inner.x,
                row_y,
                inner.width,
                1,
                ClickTarget::ModalOption(idx),
            );
        }
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn kv_line(key: &str, value: &str, key_w: usize, total_w: usize, theme: &Theme) -> Line<'static> {
    let k_col = pad_or_truncate(key, key_w.min(total_w / 2));
    let v_col = truncate_chars(value, total_w.saturating_sub(k_col.chars().count() + 4));
    Line::from(vec![
        Span::raw("  "),
        Span::styled(
            k_col,
            Style::default()
                .fg(theme.accent_secondary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(v_col, Style::default().fg(theme.fg)),
    ])
}

fn status_dot(status: ItemStatus, theme: &Theme) -> (&'static str, ratatui::style::Color) {
    match status {
        ItemStatus::None => ("·", theme.fg_dim),
        ItemStatus::Ok => ("●", theme.success),
        ItemStatus::Inactive => ("○", theme.fg_dim),
        ItemStatus::Warning => ("▲", theme.warning),
        ItemStatus::Error => ("✕", theme.error),
    }
}

fn on_off(b: bool) -> String {
    if b {
        "on".to_string()
    } else {
        "off".to_string()
    }
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
