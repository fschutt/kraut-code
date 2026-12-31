use crate::tui_v2::theme::ThemeId;
use crate::tui_v2::view_model::{
    ActiveModal, BackgroundActionKind, BackgroundModalState, ClickTarget, EffortLevelView, HelpTab,
    PermissionChoice, PermissionModeView, SANDBOX_CONFIG_ROW_COUNT, SANDBOX_FIELD_COUNT,
    SandboxModalTab, ScreenPhase, TuiCommand, TuiExit, TuiState, apply_sandbox_edit,
    clamp_char_boundary, sandbox_field_edit_seed, toggle_sandbox_field,
};
use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

/// Handle a single keyboard event, mutating `state` and returning zero or more `TuiCommand`s.
pub fn handle_key_event(state: &mut TuiState, key: KeyEvent) -> Vec<TuiCommand> {
    // Only respond to key press / repeat events (avoid double firing on Windows/Kitty release events).
    if matches!(key.kind, KeyEventKind::Release) {
        return Vec::new();
    }

    match state.phase {
        ScreenPhase::TrustDialog => handle_trust_key(state, key),
        ScreenPhase::SandboxConfig { .. } => handle_sandbox_config_key(state, key),
        ScreenPhase::Main => {
            if state.active_modal.is_some() {
                handle_modal_key(state, key)
            } else {
                handle_main_key(state, key)
            }
        }
    }
}

/// Handle mouse scroll wheel, hover, and click events across transcript, chrome, and modals.
pub fn handle_mouse_event(state: &mut TuiState, mouse: MouseEvent) -> Vec<TuiCommand> {
    handle_mouse_event_redraw(state, mouse).0
}

/// Like [`handle_mouse_event`], but also reports whether the visual state changed and needs a redraw.
pub fn handle_mouse_event_redraw(
    state: &mut TuiState,
    mouse: MouseEvent,
) -> (Vec<TuiCommand>, bool) {
    if state.phase != ScreenPhase::Main {
        return (Vec::new(), false);
    }

    if matches!(mouse.kind, MouseEventKind::Moved) {
        let changed = handle_mouse_hover(state, mouse.column, mouse.row);
        return (Vec::new(), changed);
    }

    if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
        return (handle_left_click(state, mouse.column, mouse.row), true);
    }

    let step = state.config.scroll_speed.max(1) as usize;
    let up = match mouse.kind {
        MouseEventKind::ScrollUp => true,
        MouseEventKind::ScrollDown => false,
        _ => return (Vec::new(), false),
    };

    // Never scroll the background transcript when ANY modal/overlay is open.
    if let Some(modal) = &mut state.active_modal {
        match modal {
            ActiveModal::ContextModal { scroll }
            | ActiveModal::DiffModal { scroll, .. }
            | ActiveModal::HelpModal { scroll, .. }
            | ActiveModal::PermissionsModal { scroll, .. }
            | ActiveModal::ListInspectorModal { scroll, .. }
            | ActiveModal::OverviewModal { scroll, .. }
            | ActiveModal::ModelPicker { scroll, .. }
            | ActiveModal::ResumePicker { scroll, .. }
            | ActiveModal::RewindPicker { scroll, .. }
            | ActiveModal::ArchiveModal { scroll, .. } => {
                if up {
                    *scroll = scroll.saturating_sub(step);
                } else {
                    *scroll = scroll.saturating_add(step);
                }
            }
            ActiveModal::BackgroundModal(bg) => {
                if up {
                    bg.scroll = bg.scroll.saturating_sub(step);
                } else {
                    let max_s = bg.items.len().saturating_sub(1);
                    bg.scroll = bg.scroll.saturating_add(step).min(max_s);
                }
            }
            ActiveModal::UsageModal => {
                if up {
                    state.usage_scroll = state.usage_scroll.saturating_sub(step);
                } else {
                    state.usage_scroll = state.usage_scroll.saturating_add(step);
                }
            }
            _ => {}
        }
        return (Vec::new(), true);
    }

    scroll_transcript(state, up, step);
    (Vec::new(), true)
}

fn handle_mouse_hover(state: &mut TuiState, col: u16, row: u16) -> bool {
    let hit = state
        .click_regions
        .iter()
        .rev()
        .find(|r| r.contains(col, row))
        .map(|r| r.target.clone());
    let mut changed = state.hovered_target != hit;
    state.hovered_target = hit.clone();

    if let Some(target) = hit {
        match target {
            ClickTarget::ModalOption(idx) => {
                if let Some(modal) = &mut state.active_modal {
                    match modal {
                        ActiveModal::ExitConfirmModal { selected, .. } if idx < 3 => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::EffortPicker { selected }
                            if idx < EffortLevelView::ALL.len() =>
                        {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::PermissionsModal { tab, selected, .. }
                            if *tab == 0 && idx < PermissionModeView::ALL.len() =>
                        {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::RunNetworkModal {
                            options, selected, ..
                        } if idx < options.len() => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::AzciActionModal {
                            options, selected, ..
                        } if idx < options.len() => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::BackgroundModal(bg) if idx < bg.items.len() => {
                            if bg.selected != idx {
                                bg.selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::SandboxModal {
                            tab: SandboxModalTab::Policy,
                            selected,
                            ..
                        } if idx < SANDBOX_FIELD_COUNT => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::SandboxModal {
                            tab: SandboxModalTab::Needs,
                            selected,
                            needs,
                            ..
                        } if idx < needs.len() => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::ApiErrorModal { selected, .. }
                        | ActiveModal::SearchPaymentsModal { selected, .. }
                        | ActiveModal::KevOptInModal { selected, .. }
                        | ActiveModal::ConfigModal { selected }
                        | ActiveModal::ThemePicker { selected, .. }
                        | ActiveModal::ModelPicker { selected, .. }
                        | ActiveModal::ResumePicker { selected, .. }
                        | ActiveModal::RewindPicker { selected, .. }
                        | ActiveModal::ArchiveModal { selected, .. }
                        | ActiveModal::ListInspectorModal { selected, .. } => {
                            if *selected != idx {
                                *selected = idx;
                                changed = true;
                            }
                        }
                        ActiveModal::PermissionPromptModal(prompt) if idx < 3 => {
                            if prompt.selected != idx {
                                prompt.selected = idx;
                                changed = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
            ClickTarget::SlashOption(idx) if state.active_modal.is_none() => {
                if state.slash_selected != idx {
                    state.slash_selected = idx;
                    changed = true;
                }
            }
            _ => {}
        }
    }
    changed
}

fn request_quit(state: &mut TuiState) -> Vec<TuiCommand> {
    let running = state.running_background_items();
    if !running.is_empty() {
        state.hovered_target = None;
        state.active_modal = Some(ActiveModal::ExitConfirmModal {
            items: running,
            selected: 0,
        });
        return Vec::new();
    }
    state.quit_exit = Some(TuiExit::Quit);
    state.should_quit = true;
    vec![TuiCommand::Quit]
}

fn handle_left_click(state: &mut TuiState, col: u16, row: u16) -> Vec<TuiCommand> {
    let hit = state
        .click_regions
        .iter()
        .rev()
        .find(|r| r.contains(col, row))
        .map(|r| r.target.clone());

    if state.active_modal.is_some() {
        if let Some(target) = hit {
            return handle_modal_click(state, target);
        }
        // Clicking outside dismissible modals closes them cleanly.
        if let Some((mx, my, mw, mh)) = state.modal_rect {
            let inside = col >= mx
                && col < mx.saturating_add(mw)
                && row >= my
                && row < my.saturating_add(mh);
            if !inside {
                dismiss_active_modal_on_outside_click(state);
            }
        }
        return Vec::new();
    }

    if let Some(target) = hit {
        match target {
            ClickTarget::EffortHint => {
                let idx = EffortLevelView::ALL
                    .iter()
                    .position(|e| *e == state.effort)
                    .unwrap_or(0);
                state.active_modal = Some(ActiveModal::EffortPicker { selected: idx });
                return Vec::new();
            }
            ClickTarget::FooterBackground => {
                open_background_modal(state);
                return vec![TuiCommand::OpenBackgroundManager];
            }
            ClickTarget::FooterSandbox => {
                state.active_modal = Some(ActiveModal::SandboxModal {
                    tab: SandboxModalTab::Policy,
                    selected: 0,
                    policy: state.sandbox_policy.clone(),
                    editing: None,
                    needs: Vec::new(),
                    overlay_files: Vec::new(),
                });
                return vec![TuiCommand::OpenSandboxPermissions];
            }
            ClickTarget::JumpToBottom => {
                state.auto_scroll = true;
                state.scroll = state
                    .total_rendered_lines
                    .saturating_sub(state.last_viewport_height);
                return Vec::new();
            }
            ClickTarget::ToolEntry(entry_idx) => {
                toggle_tool_expanded(state, entry_idx);
                return Vec::new();
            }
            ClickTarget::SlashOption(idx) => {
                if let Some(item) = state.filtered_slash_commands().get(idx).copied() {
                    let cmd = item.command.clone();
                    if item.args.is_empty() {
                        state.clear_input();
                        return submit_slash(state, cmd, String::new());
                    } else {
                        state.set_input(format!("{cmd} "));
                    }
                }
                return Vec::new();
            }
            ClickTarget::ModalOption(_)
            | ClickTarget::ModalTab(_)
            | ClickTarget::SandboxNeedAction { .. }
            | ClickTarget::BackgroundAction { .. }
            | ClickTarget::BackgroundConcurrencyDelta(_) => return Vec::new(),
        }
    }

    if let Some(&(_, _, entry_idx)) = state
        .tool_hitboxes
        .iter()
        .find(|&&(y_start, y_end, _)| row >= y_start && row < y_end)
    {
        toggle_tool_expanded(state, entry_idx);
    }
    Vec::new()
}

fn toggle_tool_expanded(state: &mut TuiState, entry_idx: usize) {
    if !state.expanded_tools.remove(&entry_idx) {
        state.expanded_tools.insert(entry_idx);
    }
    let expanded = state.is_tool_expanded(entry_idx);
    state.status_message = Some(
        if expanded {
            "Tool output expanded (click or ctrl+t to collapse)"
        } else {
            "Tool output collapsed (click or ctrl+t to expand)"
        }
        .to_string(),
    );
}

fn dismiss_active_modal_on_outside_click(state: &mut TuiState) {
    let keep = matches!(
        state.active_modal,
        Some(ActiveModal::PermissionPromptModal(_))
    );
    if keep {
        return;
    }
    if let Some(modal) = state.active_modal.take() {
        match modal {
            ActiveModal::ThemePicker { original_theme, .. } => {
                state.config.theme = original_theme;
            }
            ActiveModal::ApiErrorModal { .. } => {
                state.dismiss_api_error_pending();
            }
            _ => {}
        }
    }
}

fn open_background_modal(state: &mut TuiState) {
    state.active_modal = Some(ActiveModal::BackgroundModal(Box::new(
        BackgroundModalState {
            items: state.background_items.clone(),
            selected: 0,
            scroll: 0,
            max_concurrent: state.max_concurrent_subagents,
        },
    )));
}

fn handle_modal_click(state: &mut TuiState, target: ClickTarget) -> Vec<TuiCommand> {
    let mut cmds = Vec::new();
    match target {
        ClickTarget::ModalTab(tab_idx) => {
            if let Some(modal) = &mut state.active_modal {
                match modal {
                    ActiveModal::SandboxModal { tab, selected, .. } => {
                        if let Some(next_tab) = SandboxModalTab::ALL.get(tab_idx).copied() {
                            *tab = next_tab;
                            *selected = 0;
                        }
                    }
                    ActiveModal::PermissionsModal { tab, scroll, .. } => {
                        *tab = tab_idx.min(1);
                        *scroll = 0;
                    }
                    _ => {}
                }
            }
        }
        ClickTarget::SandboxNeedAction { idx, allow } => {
            if let Some(ActiveModal::SandboxModal {
                needs,
                policy,
                selected,
                ..
            }) = &mut state.active_modal
                && let Some(need) = needs.get_mut(idx)
            {
                *selected = idx;
                need.allowed = Some(allow);
                if allow {
                    policy.allow_need(need.kind, &need.target);
                    state.sandbox_policy = policy.clone();
                }
                let id = need.id;
                let target_name = need.target.clone();
                state.pending_access_needs = needs.iter().filter(|n| n.allowed.is_none()).count();
                state.status_message = Some(format!(
                    "{} {}",
                    if allow { "Allowed" } else { "Denied" },
                    target_name
                ));
                cmds.push(TuiCommand::ResolveAccessNeed {
                    id,
                    allow,
                    persist: true,
                });
            }
        }
        ClickTarget::BackgroundConcurrencyDelta(delta) => {
            let cur = state.max_concurrent_subagents as isize;
            let next = (cur + isize::from(delta)).clamp(1, 64) as usize;
            state.max_concurrent_subagents = next;
            if let Some(ActiveModal::BackgroundModal(bg)) = &mut state.active_modal {
                bg.max_concurrent = next;
            }
            cmds.push(TuiCommand::SetMaxConcurrentSubagents(next));
        }
        ClickTarget::BackgroundAction { idx, action } => {
            let id_opt = if let Some(ActiveModal::BackgroundModal(bg)) = &mut state.active_modal {
                bg.selected = idx.min(bg.items.len().saturating_sub(1));
                bg.items.get(idx).map(|it| (it.id.clone(), it.effort))
            } else {
                None
            };
            if let Some((id, effort)) = id_opt {
                match action {
                    BackgroundActionKind::Pause => cmds.push(TuiCommand::BackgroundPause(id)),
                    BackgroundActionKind::Stop => cmds.push(TuiCommand::BackgroundStop(id)),
                    BackgroundActionKind::Resume => {
                        state.active_modal = None;
                        cmds.push(TuiCommand::BackgroundResume(id));
                    }
                    BackgroundActionKind::SwitchModel => {
                        let next_effort = next_effort_level(effort);
                        if let Some(ActiveModal::BackgroundModal(bg)) = &mut state.active_modal
                            && let Some(item) = bg.items.get_mut(idx)
                        {
                            item.effort = next_effort;
                        }
                        cmds.push(TuiCommand::BackgroundCycleModel {
                            id,
                            model: None,
                            effort: Some(next_effort),
                        });
                    }
                }
            }
        }
        ClickTarget::ModalOption(idx) => {
            let mut dispatch_enter = false;
            if let Some(modal) = &mut state.active_modal {
                match modal {
                    ActiveModal::EffortPicker { selected } => {
                        if let Some(&level) = EffortLevelView::ALL.get(idx) {
                            *selected = idx;
                            state.effort = level;
                            cmds.push(TuiCommand::SelectEffort(level));
                            state.active_modal = None;
                        }
                    }
                    ActiveModal::PermissionsModal { tab, selected, .. } if *tab == 0 => {
                        if let Some(&mode) = PermissionModeView::ALL.get(idx) {
                            *selected = idx;
                            state.mode = mode;
                            cmds.push(TuiCommand::SetPermissionMode(mode));
                            state.active_modal = None;
                        }
                    }
                    ActiveModal::RunNetworkModal {
                        target,
                        options,
                        selected,
                    } => {
                        if let Some(network) = options.get(idx).cloned() {
                            *selected = idx;
                            cmds.push(TuiCommand::ConfirmRunNetwork {
                                target: target.clone(),
                                network,
                            });
                            state.active_modal = None;
                        }
                    }
                    ActiveModal::AzciActionModal {
                        kind,
                        url,
                        options,
                        selected,
                        retry_target,
                        is_ci,
                        network,
                        ..
                    } => {
                        if idx < options.len() {
                            *selected = idx;
                            cmds.push(TuiCommand::AzciActionChoice {
                                kind: *kind,
                                index: idx,
                                url: url.clone(),
                                retry_target: retry_target.clone(),
                                is_ci: *is_ci,
                                network: network.clone(),
                            });
                            state.active_modal = None;
                        }
                    }
                    ActiveModal::SandboxModal {
                        tab: SandboxModalTab::Policy,
                        selected,
                        policy,
                        editing,
                        ..
                    } => {
                        if idx < SANDBOX_FIELD_COUNT {
                            *selected = idx;
                            if !toggle_sandbox_field(policy, idx)
                                && let Some(seed) = sandbox_field_edit_seed(policy, idx)
                            {
                                *editing = Some((idx, seed));
                            }
                        }
                    }
                    ActiveModal::SandboxModal {
                        tab: SandboxModalTab::Needs,
                        selected,
                        needs,
                        ..
                    } => {
                        if idx < needs.len() {
                            *selected = idx;
                        }
                    }
                    ActiveModal::BackgroundModal(bg) => {
                        if idx < bg.items.len() {
                            bg.selected = idx;
                        }
                    }
                    ActiveModal::ApiErrorModal { selected, .. }
                    | ActiveModal::SearchPaymentsModal { selected, .. } => {
                        *selected = idx;
                        dispatch_enter = true;
                    }
                    ActiveModal::ExitConfirmModal { selected, .. } if idx < 3 => {
                        *selected = idx;
                        dispatch_enter = true;
                    }
                    _ => {}
                }
            }
            if dispatch_enter {
                return handle_modal_key(state, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
        }
        _ => {}
    }
    cmds
}

fn next_effort_level(cur: EffortLevelView) -> EffortLevelView {
    let idx = EffortLevelView::ALL
        .iter()
        .position(|e| *e == cur)
        .unwrap_or(0);
    EffortLevelView::ALL[(idx + 1) % EffortLevelView::ALL.len()]
}

fn handle_trust_key(state: &mut TuiState, key: KeyEvent) -> Vec<TuiCommand> {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            state.trust.selected = 0;
            Vec::new()
        }
        KeyCode::Down | KeyCode::Char('j') => {
            state.trust.selected = 1;
            Vec::new()
        }
        KeyCode::Char('1') => {
            state.trust.selected = 0;
            Vec::new()
        }
        KeyCode::Char('2') => {
            state.trust.selected = 1;
            Vec::new()
        }
        KeyCode::Tab | KeyCode::BackTab => {
            state.trust.selected = 1 - state.trust.selected;
            Vec::new()
        }
        KeyCode::Enter => {
            if state.trust.is_trusted_selected() {
                state.phase = ScreenPhase::Main;
                vec![TuiCommand::TrustConfirmed]
            } else {
                state.quit_exit = Some(TuiExit::TrustDeclined);
                state.should_quit = true;
                vec![TuiCommand::TrustDeclined]
            }
        }
        KeyCode::Esc | KeyCode::Char('q') => {
            state.quit_exit = Some(TuiExit::TrustDeclined);
            state.should_quit = true;
            vec![TuiCommand::TrustDeclined]
        }
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.quit_exit = Some(TuiExit::TrustDeclined);
            state.should_quit = true;
            vec![TuiCommand::TrustDeclined]
        }
        _ => Vec::new(),
    }
}

fn handle_sandbox_config_key(state: &mut TuiState, key: KeyEvent) -> Vec<TuiCommand> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let mut confirm_policy = None;
    let mut status_update: Option<Option<String>> = None;
    let mut quit = false;

    if let ScreenPhase::SandboxConfig {
        policy,
        selected,
        editing,
    } = &mut state.phase
    {
        if let Some((row, buf)) = editing.as_mut() {
            match key.code {
                KeyCode::Esc => {
                    *editing = None;
                }
                KeyCode::Enter => {
                    let target_row = *row;
                    let value = buf.clone();
                    let note = apply_sandbox_edit(policy, target_row, &value);
                    status_update = Some(note);
                    *editing = None;
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char('u') if ctrl => {
                    buf.clear();
                }
                KeyCode::Char(c) if !ctrl && !alt => {
                    buf.push(c);
                }
                _ => {}
            }
        } else {
            match key.code {
                KeyCode::Esc => {
                    quit = true;
                }
                KeyCode::Char('c') if ctrl => {
                    quit = true;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = if *selected == 0 {
                        SANDBOX_CONFIG_ROW_COUNT.saturating_sub(1)
                    } else {
                        selected.saturating_sub(1)
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1) % SANDBOX_CONFIG_ROW_COUNT;
                }
                KeyCode::Char('s') => {
                    confirm_policy = Some((**policy).clone());
                }
                KeyCode::Char(' ') => {
                    if *selected >= SANDBOX_FIELD_COUNT {
                        confirm_policy = Some((**policy).clone());
                    } else if !toggle_sandbox_field(policy, *selected)
                        && let Some(seed) = sandbox_field_edit_seed(policy, *selected)
                    {
                        *editing = Some((*selected, seed));
                    }
                }
                KeyCode::Enter => {
                    if *selected >= SANDBOX_FIELD_COUNT {
                        confirm_policy = Some((**policy).clone());
                    } else if let Some(seed) = sandbox_field_edit_seed(policy, *selected) {
                        *editing = Some((*selected, seed));
                    } else {
                        toggle_sandbox_field(policy, *selected);
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(note) = status_update {
        state.status_message = note;
    }
    if quit {
        state.quit_exit = Some(TuiExit::Quit);
        state.should_quit = true;
        return vec![TuiCommand::Quit];
    }
    if let Some(policy) = confirm_policy {
        state.sandbox_policy = policy.clone();
        state.phase = ScreenPhase::Main;
        state.status_message = Some("Sandbox policy applied.".to_string());
        return vec![TuiCommand::ConfirmSandboxPolicy(policy)];
    }
    Vec::new()
}

fn handle_main_key(state: &mut TuiState, key: KeyEvent) -> Vec<TuiCommand> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // Global shortcuts
    match key.code {
        KeyCode::BackTab => {
            state.mode = state.mode.cycle_next();
            return vec![TuiCommand::SetPermissionMode(state.mode)];
        }
        KeyCode::Char('o') if ctrl => {
            state.config.focus_mode = !state.config.focus_mode;
            return vec![TuiCommand::ConfigChanged(state.config.clone())];
        }
        KeyCode::Char('p') if ctrl => {
            state.active_modal = Some(ActiveModal::SandboxModal {
                tab: SandboxModalTab::Policy,
                selected: 0,
                policy: state.sandbox_policy.clone(),
                editing: None,
                needs: Vec::new(),
                overlay_files: Vec::new(),
            });
            return vec![TuiCommand::OpenSandboxPermissions];
        }
        KeyCode::Char('t') if ctrl => {
            state.tools_expanded = !state.tools_expanded;
            state.expanded_tools.clear();
            state.status_message = Some(
                if state.tools_expanded {
                    "Expanded tool outputs (ctrl+t to collapse)"
                } else {
                    "Collapsed tool outputs (ctrl+t to expand)"
                }
                .to_string(),
            );
            return Vec::new();
        }
        KeyCode::Char('l') if ctrl => {
            state.entries.clear();
            state.scroll = 0;
            state.auto_scroll = true;
            state.expanded_tools.clear();
            state.tool_hitboxes.clear();
            return Vec::new();
        }
        KeyCode::Char('c') if ctrl => {
            let now = std::time::Instant::now();
            let double = state
                .last_ctrl_c_at
                .is_some_and(|t| now.duration_since(t) <= std::time::Duration::from_millis(1500));
            if state.busy {
                if double {
                    return request_quit(state);
                }
                state.last_ctrl_c_at = Some(now);
                state.status_message = Some("Interrupted · press Ctrl+C again to quit".to_string());
                return vec![TuiCommand::InterruptTurn];
            } else if !state.input.is_empty() && !double {
                state.clear_input();
                state.last_ctrl_c_at = Some(now);
                state.status_message =
                    Some("Cleared input · press Ctrl+C again to quit".to_string());
                return Vec::new();
            } else {
                return request_quit(state);
            }
        }
        KeyCode::Char('d') if ctrl => {
            if state.input.is_empty() {
                return request_quit(state);
            }
            state.delete_forward();
            return Vec::new();
        }
        KeyCode::Esc => {
            if state.is_slash_popup_open() {
                state.slash_dismissed = true;
                return Vec::new();
            }
            if state.busy {
                state.status_message = Some("Interrupting…".to_string());
                return vec![TuiCommand::InterruptTurn];
            }
            return Vec::new();
        }
        KeyCode::Char('v') if ctrl => {
            return vec![TuiCommand::PasteClipboardImage];
        }
        KeyCode::PageUp => {
            let page = state.last_viewport_height.saturating_sub(2).max(4);
            scroll_transcript(state, true, page);
            return Vec::new();
        }
        KeyCode::PageDown => {
            let page = state.last_viewport_height.saturating_sub(2).max(4);
            scroll_transcript(state, false, page);
            return Vec::new();
        }
        KeyCode::Home if shift => {
            state.extend_selection_home();
            return Vec::new();
        }
        KeyCode::End if shift => {
            state.extend_selection_end();
            return Vec::new();
        }
        KeyCode::End if ctrl || state.input.is_empty() => {
            state.auto_scroll = true;
            state.scroll = state
                .total_rendered_lines
                .saturating_sub(state.last_viewport_height);
            return Vec::new();
        }
        KeyCode::Home if ctrl => {
            state.auto_scroll = false;
            state.scroll = 0;
            return Vec::new();
        }
        _ => {}
    }

    // Slash popup navigation when visible
    if state.is_slash_popup_open() {
        let count = state.filtered_slash_commands().len();
        match key.code {
            KeyCode::Up => {
                state.slash_selected = if state.slash_selected == 0 {
                    count.saturating_sub(1)
                } else {
                    state.slash_selected - 1
                };
                return Vec::new();
            }
            KeyCode::Down => {
                state.slash_selected = (state.slash_selected + 1) % count.max(1);
                return Vec::new();
            }
            KeyCode::Tab => {
                if let Some(item) = state
                    .filtered_slash_commands()
                    .get(state.slash_selected)
                    .copied()
                {
                    let completed = if item.args.is_empty() {
                        item.command.clone()
                    } else {
                        format!("{} ", item.command)
                    };
                    state.set_input(completed);
                }
                return Vec::new();
            }
            KeyCode::Enter if !shift && !alt => {
                if let Some(item) = state
                    .filtered_slash_commands()
                    .get(state.slash_selected)
                    .copied()
                {
                    let cmd = item.command.clone();
                    state.clear_input();
                    return submit_slash(state, cmd, String::new());
                }
            }
            _ => {}
        }
    }

    // Normal prompt editing & history
    match key.code {
        KeyCode::Enter if shift || alt => {
            state.insert_char('\n');
            Vec::new()
        }
        KeyCode::Char('j') if ctrl => {
            state.insert_char('\n');
            Vec::new()
        }
        KeyCode::Enter => {
            let text = state.input.trim().to_string();
            if text.is_empty() {
                return Vec::new();
            }
            if state.history.last().is_none_or(|h| h != &text) {
                state.history.push(text.clone());
            }
            state.clear_input();
            state.auto_scroll = true;

            if text.starts_with('/') {
                let mut parts = text.splitn(2, char::is_whitespace);
                let cmd = parts.next().unwrap_or_default().to_string();
                let args = parts.next().unwrap_or_default().trim().to_string();
                submit_slash(state, cmd, args)
            } else {
                vec![TuiCommand::SubmitPrompt(text)]
            }
        }
        KeyCode::Backspace => {
            if ctrl || alt {
                state.delete_word_back();
            } else {
                state.backspace();
            }
            Vec::new()
        }
        KeyCode::Char('w') if ctrl => {
            state.delete_word_back();
            Vec::new()
        }
        KeyCode::Char('u') if ctrl => {
            if !state.delete_selection() {
                let end = clamp_char_boundary(&state.input, state.cursor_pos);
                state.input.drain(..end);
                state.cursor_pos = 0;
                state.clear_selection();
            }
            Vec::new()
        }
        KeyCode::Char('k') if ctrl => {
            if !state.delete_selection() {
                let pos = clamp_char_boundary(&state.input, state.cursor_pos);
                state.input.truncate(pos);
                state.clear_selection();
            }
            Vec::new()
        }
        KeyCode::Delete => {
            if ctrl || alt {
                state.delete_word_forward();
            } else {
                state.delete_forward();
            }
            Vec::new()
        }
        KeyCode::Left => {
            if (ctrl || alt) && shift {
                state.extend_selection_word_left();
            } else if shift {
                state.extend_selection_left();
            } else if ctrl || alt {
                state.move_cursor_word_left();
            } else {
                state.move_cursor_left();
            }
            Vec::new()
        }
        KeyCode::Right => {
            if (ctrl || alt) && shift {
                state.extend_selection_word_right();
            } else if shift {
                state.extend_selection_right();
            } else if ctrl || alt {
                state.move_cursor_word_right();
            } else {
                state.move_cursor_right();
            }
            Vec::new()
        }
        KeyCode::Home => {
            state.move_cursor_home();
            Vec::new()
        }
        KeyCode::Char('a') if ctrl => {
            state.select_all_input();
            Vec::new()
        }
        KeyCode::End => {
            state.move_cursor_end();
            Vec::new()
        }
        KeyCode::Char('e') if ctrl => {
            state.move_cursor_end();
            Vec::new()
        }
        KeyCode::Up => {
            if !state.history.is_empty() {
                match state.history_idx {
                    None => {
                        state.draft_before_history = state.input.clone();
                        let last = state.history.len() - 1;
                        state.history_idx = Some(last);
                        let val = state.history[last].clone();
                        state.set_input(val);
                    }
                    Some(i) if i > 0 => {
                        let ni = i - 1;
                        state.history_idx = Some(ni);
                        let val = state.history[ni].clone();
                        state.set_input(val);
                    }
                    _ => {}
                }
            }
            Vec::new()
        }
        KeyCode::Down => {
            if let Some(i) = state.history_idx {
                if i + 1 < state.history.len() {
                    let ni = i + 1;
                    state.history_idx = Some(ni);
                    let val = state.history[ni].clone();
                    state.set_input(val);
                } else {
                    state.history_idx = None;
                    let draft = std::mem::take(&mut state.draft_before_history);
                    state.set_input(draft);
                }
                Vec::new()
            } else if state.input.is_empty() && state.active_background_count() > 0 {
                open_background_modal(state);
                vec![TuiCommand::OpenBackgroundManager]
            } else {
                Vec::new()
            }
        }
        KeyCode::Char(c) if !ctrl && !alt => {
            state.insert_char(c);
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// Handles slash commands: opens built-in interactive modals immediately AND emits
/// `TuiCommand::SubmitSlash` so the host can refresh live backend data or handle extensions.
fn submit_slash(state: &mut TuiState, command: String, args: String) -> Vec<TuiCommand> {
    let lower = command.to_ascii_lowercase();
    let mut cmds = Vec::new();

    match lower.as_str() {
        "/exit" | "/quit" => {
            return request_quit(state);
        }
        "/clear" => {
            state.entries.clear();
            state.scroll = 0;
            state.auto_scroll = true;
            state.expanded_tools.clear();
            state.tool_hitboxes.clear();
        }
        "/expand" => {
            state.tools_expanded = !state.tools_expanded;
            state.expanded_tools.clear();
            state.status_message = Some(
                if state.tools_expanded {
                    "Expanded tool outputs (ctrl+t to collapse)"
                } else {
                    "Collapsed tool outputs (ctrl+t to expand)"
                }
                .to_string(),
            );
            return cmds;
        }
        "/model" if args.is_empty() => {
            state.active_modal = Some(ActiveModal::ModelPicker {
                filter: String::new(),
                selected: 0,
                scroll: 0,
            });
            return cmds;
        }
        "/effort" => {
            if args.is_empty() {
                let idx = EffortLevelView::ALL
                    .iter()
                    .position(|e| *e == state.effort)
                    .unwrap_or(0);
                state.active_modal = Some(ActiveModal::EffortPicker { selected: idx });
                return cmds;
            } else if let Ok(level) = args.parse::<EffortLevelView>() {
                state.effort = level;
                cmds.push(TuiCommand::SelectEffort(level));
                return cmds;
            }
        }
        "/permissions" => {
            let idx = PermissionModeView::ALL
                .iter()
                .position(|m| *m == state.mode)
                .unwrap_or(0);
            state.active_modal = Some(ActiveModal::PermissionsModal {
                tab: 0,
                selected: idx,
                scroll: 0,
            });
            return cmds;
        }
        "/resume" if args.is_empty() => {
            // Fall through to SubmitSlash so main.rs loads fresh sessions before opening modal.
        }
        "/context" | "/diff" | "/rewind" | "/checkpoint" | "/undo" | "/usage" | "/cost"
        | "/stats" => {
            // Fall through to SubmitSlash so main.rs populates real live data before opening modal.
        }
        "/config" | "/settings" => {
            state.active_modal = Some(ActiveModal::ConfigModal { selected: 0 });
            return cmds;
        }
        "/theme" | "/color" => {
            if args.is_empty() {
                let idx = ThemeId::ALL
                    .iter()
                    .position(|t| *t == state.config.theme)
                    .unwrap_or(0);
                state.active_modal = Some(ActiveModal::ThemePicker {
                    selected: idx,
                    original_theme: state.config.theme,
                });
                return cmds;
            } else if let Ok(id) = args.parse::<ThemeId>() {
                state.config.theme = id;
                cmds.push(TuiCommand::SelectTheme(id));
                return cmds;
            }
        }
        "/bg" | "/agents" | "/tasks" if args.is_empty() => {
            open_background_modal(state);
            return vec![TuiCommand::OpenBackgroundManager];
        }
        "/help" => {
            state.active_modal = Some(ActiveModal::HelpModal {
                tab: HelpTab::SlashCommands,
                scroll: 0,
            });
            return cmds;
        }
        "/btw" => {
            if args.is_empty() {
                state.active_modal = Some(ActiveModal::BtwOverlay {
                    question: String::new(),
                    answer: String::new(),
                    streaming: false,
                    submitted: false,
                });
                return cmds;
            } else {
                state.active_modal = Some(ActiveModal::BtwOverlay {
                    question: args.clone(),
                    answer: String::new(),
                    streaming: true,
                    submitted: true,
                });
                return vec![TuiCommand::SubmitBtw(args)];
            }
        }
        _ => {}
    }

    cmds.push(TuiCommand::SubmitSlash { command, args });
    cmds
}

fn handle_modal_key(state: &mut TuiState, key: KeyEvent) -> Vec<TuiCommand> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let mut modal = match state.active_modal.take() {
        Some(m) => m,
        None => return Vec::new(),
    };

    // Ctrl+C closes modal cleanly (rather than killing the app unexpectedly).
    if matches!(key.code, KeyCode::Char('c')) && ctrl {
        match modal {
            ActiveModal::ThemePicker { original_theme, .. } => {
                state.config.theme = original_theme;
            }
            ActiveModal::ApiErrorModal { .. } => {
                state.dismiss_api_error_pending();
            }
            _ => {}
        }
        return Vec::new();
    }

    let mut close = false;
    let mut cmds = Vec::new();

    match &mut modal {
        ActiveModal::ApiErrorModal {
            kind,
            provider,
            selected,
            key_input,
            entering_key,
            ..
        } => {
            if *entering_key {
                match key.code {
                    KeyCode::Esc => {
                        *entering_key = false;
                        key_input.clear();
                    }
                    KeyCode::Enter => {
                        let trimmed = key_input.trim().to_string();
                        if !trimmed.is_empty() {
                            // Auto-route pasted key to the right provider when prefix is known.
                            let target_provider = kraut_config::detect_provider_from_key(&trimmed)
                                .map(str::to_string)
                                .unwrap_or_else(|| provider.clone());
                            cmds.push(TuiCommand::SaveApiKey {
                                provider: target_provider,
                                key: trimmed,
                            });
                            state.pending_error_for_dismiss = None;
                            close = true;
                        }
                    }
                    KeyCode::Backspace => {
                        key_input.pop();
                    }
                    KeyCode::Char(c) if !ctrl => {
                        key_input.push(c);
                    }
                    _ => {}
                }
            } else {
                const OPTION_COUNT: usize = 6;
                let trigger = |idx: usize,
                               state: &mut TuiState,
                               provider: &str,
                               entering_key: &mut bool,
                               cmds: &mut Vec<TuiCommand>|
                 -> bool {
                    match idx {
                        0 => {
                            *entering_key = true;
                            false
                        }
                        1 => {
                            state.pending_error_for_dismiss = None;
                            state.active_modal = Some(ActiveModal::ModelPicker {
                                filter: String::new(),
                                selected: 0,
                                scroll: 0,
                            });
                            true
                        }
                        2 => {
                            state.pending_error_for_dismiss = None;
                            state.active_modal = Some(ActiveModal::UsageModal);
                            true
                        }
                        3 => {
                            let _ = kind;
                            state.pending_error_for_dismiss = None;
                            cmds.push(TuiCommand::SubmitSlash {
                                command: "keys".into(),
                                args: provider.to_string(),
                            });
                            true
                        }
                        4 => {
                            state.pending_error_for_dismiss = None;
                            cmds.push(TuiCommand::SubmitSlash {
                                command: "providers".into(),
                                args: provider.to_string(),
                            });
                            true
                        }
                        _ => {
                            state.dismiss_api_error_pending();
                            true
                        }
                    }
                };
                match key.code {
                    KeyCode::Esc => {
                        state.dismiss_api_error_pending();
                        close = true;
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        *selected = selected.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        *selected = (*selected + 1).min(OPTION_COUNT - 1);
                    }
                    KeyCode::Char(d @ '1'..='6') => {
                        let idx = (d as u8 - b'1') as usize;
                        close = trigger(idx, state, provider, entering_key, &mut cmds);
                    }
                    KeyCode::Enter => {
                        close = trigger(*selected, state, provider, entering_key, &mut cmds);
                    }
                    _ => {}
                }
                if matches!(key.code, KeyCode::Enter | KeyCode::Char('1'..='6'))
                    && state.active_modal.is_some()
                {
                    // Replaced by ModelPicker / UsageModal — don't overwrite with ApiErrorModal.
                    return cmds;
                }
            }
        }
        ActiveModal::SearchPaymentsModal { selected, .. } => {
            const SEARCH_OPTIONS: &[&str] = &[
                "brave",
                "brave-x402",
                "cdp",
                "duckduckgo",
                "key",
                "off",
                "layered",
            ];
            let mut opened_key_modal = false;
            let mut apply =
                |idx: usize, state: &mut TuiState, cmds: &mut Vec<TuiCommand>| match SEARCH_OPTIONS
                    .get(idx)
                    .copied()
                    .unwrap_or("brave")
                {
                    "key" => {
                        state.active_modal = Some(ActiveModal::ApiErrorModal {
                            kind: crate::tui_v2::view_model::ApiErrorKind::Auth,
                            provider: "brave".into(),
                            message: "Paste your Brave Search API key to store in OS keyring."
                                .into(),
                            warnings: Vec::new(),
                            selected: 0,
                            key_input: String::new(),
                            entering_key: true,
                        });
                        opened_key_modal = true;
                    }
                    mode => {
                        cmds.push(TuiCommand::SelectSearchProvider(mode.to_string()));
                    }
                };
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1).min(SEARCH_OPTIONS.len() - 1);
                }
                KeyCode::Char(d @ '1'..='7') => {
                    let idx = (d as u8 - b'1') as usize;
                    apply(idx, state, &mut cmds);
                    if opened_key_modal {
                        return cmds;
                    }
                    close = true;
                }
                KeyCode::Enter => {
                    apply(*selected, state, &mut cmds);
                    if opened_key_modal {
                        return cmds;
                    }
                    close = true;
                }
                _ => {}
            }
        }
        ActiveModal::OverviewModal { scroll, .. } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => close = true,
            KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
            KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
            KeyCode::PageDown => *scroll = scroll.saturating_add(10),
            _ => {}
        },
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
            if let Some(field) = *editing_date {
                let target = if field == 0 {
                    &mut *date_from
                } else {
                    &mut *date_to
                };
                match key.code {
                    KeyCode::Esc | KeyCode::Enter => {
                        *editing_date = None;
                        *selected = 0;
                        *scroll = 0;
                    }
                    KeyCode::Tab | KeyCode::BackTab => {
                        *editing_date = Some(1 - field);
                    }
                    KeyCode::Backspace => {
                        target.pop();
                        *selected = 0;
                        *scroll = 0;
                    }
                    KeyCode::Char(c) if (c.is_ascii_digit() || c == '-') && target.len() < 10 => {
                        target.push(c);
                        *selected = 0;
                        *scroll = 0;
                    }
                    _ => {}
                }
            } else {
                let visible_idxs: Vec<usize> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| {
                        (date_from.is_empty() || r.modified_date.as_str() >= date_from.as_str())
                            && (date_to.is_empty() || r.modified_date.as_str() <= date_to.as_str())
                    })
                    .map(|(i, _)| i)
                    .collect();
                let count = visible_idxs.len();
                match key.code {
                    KeyCode::Esc => close = true,
                    KeyCode::Char('f') => {
                        *editing_date = Some(0);
                        *status =
                            Some("Editing From date (YYYY-MM-DD) · Tab To · Enter done".into());
                    }
                    KeyCode::Char('t') => {
                        *editing_date = Some(1);
                        *status =
                            Some("Editing To date (YYYY-MM-DD) · Tab From · Enter done".into());
                    }
                    KeyCode::Char('c') => {
                        date_from.clear();
                        date_to.clear();
                        *selected = 0;
                        *scroll = 0;
                        *status = Some("Cleared date range filter (showing oldest first).".into());
                    }
                    KeyCode::Up | KeyCode::Char('k') if count > 0 => {
                        *selected = selected.saturating_sub(1);
                        if *selected < *scroll {
                            *scroll = *selected;
                        }
                    }
                    KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                        *selected = (*selected + 1).min(count - 1);
                        let page = 12usize;
                        if *selected >= *scroll + page {
                            *scroll = selected.saturating_sub(page - 1);
                        }
                    }
                    KeyCode::Char(' ') => {
                        if let Some(&real_idx) = visible_idxs.get(*selected)
                            && let Some(row) = rows.get_mut(real_idx)
                        {
                            row.selected_for_archive = !row.selected_for_archive;
                            *status = None;
                        }
                    }
                    KeyCode::Char('a') => {
                        let all_selected = !visible_idxs.is_empty()
                            && visible_idxs
                                .iter()
                                .all(|&i| rows.get(i).is_some_and(|r| r.selected_for_archive));
                        for &i in &visible_idxs {
                            if let Some(row) = rows.get_mut(i) {
                                row.selected_for_archive = !all_selected;
                            }
                        }
                        *status = None;
                    }
                    KeyCode::Enter => {
                        let ids: Vec<String> = visible_idxs
                            .iter()
                            .filter_map(|&i| rows.get(i))
                            .filter(|r| r.selected_for_archive)
                            .map(|r| r.id.clone())
                            .collect();
                        if ids.is_empty() {
                            *status = Some(
                                "No sessions selected in range — press Space to toggle or 'a' for all."
                                    .into(),
                            );
                        } else {
                            let msg = format!("Archiving {} session(s) (oldest first)…", ids.len());
                            *progress = Some((0, ids.len(), msg.clone()));
                            *status = Some(msg);
                            cmds.push(TuiCommand::ArchiveSessions(ids));
                        }
                    }
                    _ => {}
                }
            }
        }
        ActiveModal::KevOptInModal { selected, .. } => {
            let emit = |idx: usize, cmds: &mut Vec<TuiCommand>| match idx {
                0 => cmds.push(TuiCommand::KevOptInDecision {
                    download: true,
                    remember: true,
                }),
                1 => cmds.push(TuiCommand::KevOptInDecision {
                    download: false,
                    remember: true,
                }),
                _ => cmds.push(TuiCommand::KevOptInDecision {
                    download: false,
                    remember: false,
                }),
            };
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1).min(2);
                }
                KeyCode::Char(d @ '1'..='3') => {
                    emit((d as u8 - b'1') as usize, &mut cmds);
                    close = true;
                }
                KeyCode::Enter => {
                    emit(*selected, &mut cmds);
                    close = true;
                }
                _ => {}
            }
        }
        ActiveModal::ModelPicker {
            filter,
            selected,
            scroll,
        } => {
            let count = state.filtered_models(filter).len();
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up => {
                    if count > 0 {
                        *selected = if *selected == 0 {
                            count - 1
                        } else {
                            *selected - 1
                        };
                    }
                }
                KeyCode::Down => {
                    if count > 0 {
                        *selected = (*selected + 1) % count;
                    }
                }
                KeyCode::Enter => {
                    if let Some(m) = state.filtered_models(filter).get(*selected).copied() {
                        let provider = m.provider.clone();
                        let model = m.model_id.clone();
                        state.model_name = m.display_name.clone();
                        state.provider_name = provider.clone();
                        cmds.push(TuiCommand::SelectModel { provider, model });
                    }
                    close = true;
                }
                KeyCode::Backspace => {
                    filter.pop();
                    *selected = 0;
                    *scroll = 0;
                }
                KeyCode::Char(c) if !ctrl => {
                    filter.push(c);
                    *selected = 0;
                    *scroll = 0;
                }
                _ => {}
            }
        }
        ActiveModal::EffortPicker { selected } => {
            let count = EffortLevelView::ALL.len();
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = if *selected == 0 {
                        count - 1
                    } else {
                        *selected - 1
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1) % count;
                }
                KeyCode::Enter => {
                    let level = EffortLevelView::ALL[*selected];
                    state.effort = level;
                    cmds.push(TuiCommand::SelectEffort(level));
                    close = true;
                }
                _ => {}
            }
        }
        ActiveModal::PermissionsModal {
            tab,
            selected,
            scroll,
        } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => close = true,
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                *tab = 1 - *tab;
                *scroll = 0;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if *tab == 0 {
                    let count = PermissionModeView::ALL.len();
                    *selected = if *selected == 0 {
                        count - 1
                    } else {
                        *selected - 1
                    };
                } else {
                    *scroll = scroll.saturating_sub(1);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if *tab == 0 {
                    *selected = (*selected + 1) % PermissionModeView::ALL.len();
                } else {
                    *scroll = scroll.saturating_add(1);
                }
            }
            KeyCode::Enter if *tab == 0 => {
                let mode = PermissionModeView::ALL[*selected];
                state.mode = mode;
                cmds.push(TuiCommand::SetPermissionMode(mode));
                close = true;
            }
            _ => {}
        },
        ActiveModal::ResumePicker {
            filter,
            selected,
            scroll,
        } => {
            let count = state.filtered_sessions(filter).len();
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up => {
                    if count > 0 {
                        *selected = if *selected == 0 {
                            count - 1
                        } else {
                            *selected - 1
                        };
                        if *selected < *scroll {
                            *scroll = *selected;
                        }
                    }
                }
                KeyCode::Down => {
                    if count > 0 {
                        *selected = (*selected + 1) % count;
                        if *selected >= *scroll + 6 {
                            *scroll = selected.saturating_sub(5);
                        }
                    }
                }
                KeyCode::Enter => {
                    if let Some(s) = state.filtered_sessions(filter).get(*selected).copied() {
                        cmds.push(TuiCommand::ResumeSession(s.id.clone()));
                    }
                    close = true;
                }
                KeyCode::Backspace => {
                    filter.pop();
                    *selected = 0;
                    *scroll = 0;
                }
                KeyCode::Char(c) if !ctrl => {
                    filter.push(c);
                    *selected = 0;
                    *scroll = 0;
                }
                _ => {}
            }
        }
        ActiveModal::ContextModal { scroll } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => close = true,
            KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
            _ => {}
        },
        ActiveModal::DiffModal { scroll, .. } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => close = true,
            KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
            KeyCode::PageUp => *scroll = scroll.saturating_sub(12),
            KeyCode::PageDown => *scroll = scroll.saturating_add(12),
            KeyCode::Home => *scroll = 0,
            _ => {}
        },
        ActiveModal::RewindPicker { selected, scroll } => {
            let count = state.checkpoints.len();
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    if count > 0 {
                        *selected = if *selected == 0 {
                            count - 1
                        } else {
                            *selected - 1
                        };
                        if *selected < *scroll {
                            *scroll = *selected;
                        }
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if count > 0 {
                        *selected = (*selected + 1) % count;
                    }
                }
                KeyCode::Enter => {
                    if let Some(cp) = state.checkpoints.get(*selected) {
                        cmds.push(TuiCommand::RewindCheckpoint(cp.id.clone()));
                    }
                    close = true;
                }
                _ => {}
            }
        }
        ActiveModal::ConfigModal { selected } => {
            let count = 8usize;
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => close = true,
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = if *selected == 0 {
                        count - 1
                    } else {
                        *selected - 1
                    };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1) % count;
                }
                KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ') => {
                    adjust_config(state, *selected, true);
                    cmds.push(TuiCommand::ConfigChanged(state.config.clone()));
                }
                KeyCode::Left => {
                    adjust_config(state, *selected, false);
                    cmds.push(TuiCommand::ConfigChanged(state.config.clone()));
                }
                _ => {}
            }
        }
        ActiveModal::ThemePicker {
            selected,
            original_theme,
        } => {
            let count = ThemeId::ALL.len();
            match key.code {
                KeyCode::Esc => {
                    state.config.theme = *original_theme;
                    close = true;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *selected = if *selected == 0 {
                        count - 1
                    } else {
                        *selected - 1
                    };
                    // Live preview!
                    state.config.theme = ThemeId::ALL[*selected];
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1) % count;
                    // Live preview!
                    state.config.theme = ThemeId::ALL[*selected];
                }
                KeyCode::Enter => {
                    let chosen = ThemeId::ALL[*selected];
                    state.config.theme = chosen;
                    cmds.push(TuiCommand::SelectTheme(chosen));
                    close = true;
                }
                _ => {}
            }
        }
        ActiveModal::HelpModal { tab, scroll } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') => close = true,
            KeyCode::Tab | KeyCode::Right => {
                *tab = tab.next();
                *scroll = 0;
            }
            KeyCode::BackTab | KeyCode::Left => {
                *tab = tab.prev();
                *scroll = 0;
            }
            KeyCode::Char('[') if *tab == HelpTab::Docs => {
                let n = kraut_core::BUILTIN_DOCS.len();
                state.help_doc_idx = if state.help_doc_idx == 0 {
                    n.saturating_sub(1)
                } else {
                    state.help_doc_idx - 1
                };
                *scroll = 0;
            }
            KeyCode::Char(']') if *tab == HelpTab::Docs => {
                let n = kraut_core::BUILTIN_DOCS.len().max(1);
                state.help_doc_idx = (state.help_doc_idx + 1) % n;
                *scroll = 0;
            }
            KeyCode::Char(d @ '1'..='9') if *tab == HelpTab::Docs => {
                let idx = (d as u8 - b'1') as usize;
                if idx < kraut_core::BUILTIN_DOCS.len() {
                    state.help_doc_idx = idx;
                    *scroll = 0;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
            KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
            KeyCode::PageDown => *scroll = scroll.saturating_add(10),
            _ => {}
        },
        ActiveModal::UsageModal => match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                state.usage_scroll = 0;
                close = true;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                state.usage_scroll = state.usage_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                state.usage_scroll = state.usage_scroll.saturating_add(1);
            }
            KeyCode::PageUp => {
                state.usage_scroll = state.usage_scroll.saturating_sub(8);
            }
            KeyCode::PageDown => {
                state.usage_scroll = state.usage_scroll.saturating_add(8);
            }
            _ => {}
        },
        ActiveModal::AboutModal => {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                close = true;
            }
        }
        ActiveModal::QrPairingModal { .. } => match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => close = true,
            KeyCode::Char('r') => {
                cmds.push(TuiCommand::SubmitSlash {
                    command: "/remote-control".into(),
                    args: String::new(),
                });
            }
            _ => {}
        },
        ActiveModal::ListInspectorModal {
            items,
            filter,
            selected,
            scroll,
            ..
        } => {
            let q = filter.trim().to_ascii_lowercase();
            let count = items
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
                .count();
            match key.code {
                KeyCode::Esc => close = true,
                KeyCode::Up => {
                    if count > 0 {
                        *selected = if *selected == 0 {
                            count - 1
                        } else {
                            *selected - 1
                        };
                    }
                    *scroll = scroll.saturating_sub(1);
                }
                KeyCode::Down => {
                    if count > 0 {
                        *selected = (*selected + 1) % count;
                    }
                    *scroll = scroll.saturating_add(1);
                }
                KeyCode::PageUp => *scroll = scroll.saturating_sub(8),
                KeyCode::PageDown => *scroll = scroll.saturating_add(8),
                KeyCode::Backspace => {
                    filter.pop();
                    *selected = 0;
                    *scroll = 0;
                }
                KeyCode::Char(c) if !ctrl => {
                    filter.push(c);
                    *selected = 0;
                    *scroll = 0;
                }
                _ => {}
            }
        }
        ActiveModal::PermissionPromptModal(prompt) => match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                cmds.push(TuiCommand::PermissionDecision {
                    id: prompt.id.clone(),
                    choice: PermissionChoice::AllowOnce,
                });
                close = true;
            }
            KeyCode::Char('a') | KeyCode::Char('A') => {
                cmds.push(TuiCommand::PermissionDecision {
                    id: prompt.id.clone(),
                    choice: PermissionChoice::AllowSession,
                });
                close = true;
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                cmds.push(TuiCommand::PermissionDecision {
                    id: prompt.id.clone(),
                    choice: PermissionChoice::Deny,
                });
                close = true;
            }
            KeyCode::Left | KeyCode::Up => {
                prompt.selected = if prompt.selected == 0 {
                    2
                } else {
                    prompt.selected - 1
                };
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                prompt.selected = (prompt.selected + 1) % 3;
            }
            KeyCode::Enter => {
                let choice = match prompt.selected {
                    0 => PermissionChoice::AllowOnce,
                    1 => PermissionChoice::AllowSession,
                    _ => PermissionChoice::Deny,
                };
                cmds.push(TuiCommand::PermissionDecision {
                    id: prompt.id.clone(),
                    choice,
                });
                close = true;
            }
            _ => {}
        },
        ActiveModal::BtwOverlay {
            question,
            answer,
            streaming,
            submitted,
        } => match key.code {
            KeyCode::Esc => close = true,
            KeyCode::Char('f')
                if !ctrl && *submitted && !*streaming && !answer.trim().is_empty() =>
            {
                cmds.push(TuiCommand::BranchBtw {
                    question: question.clone(),
                    answer: answer.clone(),
                    switch: false,
                });
                close = true;
            }
            KeyCode::Char('b')
                if !ctrl && *submitted && !*streaming && !answer.trim().is_empty() =>
            {
                cmds.push(TuiCommand::BranchBtw {
                    question: question.clone(),
                    answer: answer.clone(),
                    switch: true,
                });
                close = true;
            }
            KeyCode::Enter => {
                if *submitted {
                    question.clear();
                    answer.clear();
                    *streaming = false;
                    *submitted = false;
                } else if !question.trim().is_empty() {
                    let q = question.trim().to_string();
                    *streaming = true;
                    *submitted = true;
                    cmds.push(TuiCommand::SubmitBtw(q));
                }
            }
            KeyCode::Backspace if !*submitted => {
                question.pop();
            }
            KeyCode::Char(c) if !ctrl && !*submitted => {
                question.push(c);
            }
            _ => {}
        },
        ActiveModal::SandboxModal {
            tab,
            selected,
            policy,
            editing,
            needs,
            overlay_files,
        } => {
            let alt = key.modifiers.contains(KeyModifiers::ALT);
            if let Some((row, buf)) = editing.as_mut() {
                match key.code {
                    KeyCode::Esc => {
                        *editing = None;
                    }
                    KeyCode::Enter => {
                        let target_row = *row;
                        let value = buf.clone();
                        state.status_message = apply_sandbox_edit(policy, target_row, &value);
                        *editing = None;
                    }
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Char('u') if ctrl => {
                        buf.clear();
                    }
                    KeyCode::Char(c) if !ctrl && !alt => {
                        buf.push(c);
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Esc => close = true,
                    KeyCode::Tab | KeyCode::Right => {
                        *tab = tab.next();
                        *selected = 0;
                        if *tab == SandboxModalTab::Needs {
                            let max_pending_id = needs
                                .iter()
                                .filter(|n| n.allowed.is_none())
                                .map(|n| n.id)
                                .max()
                                .unwrap_or(0);
                            if max_pending_id > state.last_prompted_need_id {
                                state.last_prompted_need_id = max_pending_id;
                            }
                        }
                    }
                    KeyCode::BackTab | KeyCode::Left => {
                        *tab = tab.prev();
                        *selected = 0;
                        if *tab == SandboxModalTab::Needs {
                            let max_pending_id = needs
                                .iter()
                                .filter(|n| n.allowed.is_none())
                                .map(|n| n.id)
                                .max()
                                .unwrap_or(0);
                            if max_pending_id > state.last_prompted_need_id {
                                state.last_prompted_need_id = max_pending_id;
                            }
                        }
                    }
                    KeyCode::Char('s') => {
                        state.sandbox_policy = policy.clone();
                        cmds.push(TuiCommand::UpdateSandboxPolicy {
                            policy: policy.clone(),
                            persist: true,
                        });
                        state.status_message = Some("Sandbox policy saved & applied.".to_string());
                        close = true;
                    }
                    KeyCode::Char('m') if *tab == SandboxModalTab::Policy => {
                        policy.mode = match policy.mode {
                            kraut_core::SandboxMode::Off => kraut_core::SandboxMode::Auto,
                            kraut_core::SandboxMode::Auto => kraut_core::SandboxMode::Strict,
                            kraut_core::SandboxMode::Strict => kraut_core::SandboxMode::Off,
                        };
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let count = match tab {
                            SandboxModalTab::Policy => SANDBOX_FIELD_COUNT,
                            SandboxModalTab::Needs => needs.len(),
                            SandboxModalTab::Overlay => overlay_files.len(),
                        };
                        if count > 0 {
                            *selected = if *selected == 0 {
                                count.saturating_sub(1)
                            } else {
                                selected.saturating_sub(1)
                            };
                        }
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        let count = match tab {
                            SandboxModalTab::Policy => SANDBOX_FIELD_COUNT,
                            SandboxModalTab::Needs => needs.len(),
                            SandboxModalTab::Overlay => overlay_files.len(),
                        };
                        if count > 0 {
                            *selected = (*selected + 1) % count;
                        }
                    }
                    KeyCode::Char(' ') if *tab == SandboxModalTab::Policy => {
                        if !toggle_sandbox_field(policy, *selected)
                            && let Some(seed) = sandbox_field_edit_seed(policy, *selected)
                        {
                            *editing = Some((*selected, seed));
                        }
                    }
                    KeyCode::Enter if *tab == SandboxModalTab::Policy => {
                        if let Some(seed) = sandbox_field_edit_seed(policy, *selected) {
                            *editing = Some((*selected, seed));
                        } else {
                            toggle_sandbox_field(policy, *selected);
                        }
                    }
                    KeyCode::Char('a') | KeyCode::Char('d') if *tab == SandboxModalTab::Needs => {
                        if let Some(need) = needs.get_mut(*selected) {
                            let allow = matches!(key.code, KeyCode::Char('a'));
                            need.allowed = Some(allow);
                            if allow {
                                policy.allow_need(need.kind, &need.target);
                                state.sandbox_policy = policy.clone();
                            }
                            let id = need.id;
                            let target = need.target.clone();
                            state.pending_access_needs =
                                needs.iter().filter(|n| n.allowed.is_none()).count();
                            state.status_message = Some(format!(
                                "{} {}",
                                if allow { "Allowed" } else { "Denied" },
                                target
                            ));
                            cmds.push(TuiCommand::ResolveAccessNeed {
                                id,
                                allow,
                                persist: true,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        ActiveModal::RunNetworkModal {
            target,
            options,
            selected,
        } => match key.code {
            KeyCode::Esc => close = true,
            KeyCode::Up | KeyCode::Char('k') => {
                if !options.is_empty() {
                    *selected = if *selected == 0 {
                        options.len().saturating_sub(1)
                    } else {
                        selected.saturating_sub(1)
                    };
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !options.is_empty() {
                    *selected = (*selected + 1) % options.len();
                }
            }
            KeyCode::Enter => {
                if let Some(network) = options.get(*selected) {
                    cmds.push(TuiCommand::ConfirmRunNetwork {
                        target: target.clone(),
                        network: network.clone(),
                    });
                    close = true;
                }
            }
            _ => {}
        },
        ActiveModal::AzciActionModal {
            kind,
            url,
            options,
            selected,
            retry_target,
            is_ci,
            network,
            ..
        } => match key.code {
            KeyCode::Esc => close = true,
            KeyCode::Up | KeyCode::Char('k') => {
                if !options.is_empty() {
                    *selected = if *selected == 0 {
                        options.len().saturating_sub(1)
                    } else {
                        selected.saturating_sub(1)
                    };
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !options.is_empty() {
                    *selected = (*selected + 1) % options.len();
                }
            }
            KeyCode::Enter => {
                if *selected < options.len() {
                    cmds.push(TuiCommand::AzciActionChoice {
                        kind: *kind,
                        index: *selected,
                        url: url.clone(),
                        retry_target: retry_target.clone(),
                        is_ci: *is_ci,
                        network: network.clone(),
                    });
                }
                close = true;
            }
            _ => {}
        },
        ActiveModal::BackgroundModal(bg) => {
            let count = bg.items.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => close = true,
                KeyCode::Up | KeyCode::Char('k') if count > 0 => {
                    bg.selected = if bg.selected == 0 {
                        count.saturating_sub(1)
                    } else {
                        bg.selected.saturating_sub(1)
                    };
                    if bg.selected < bg.scroll {
                        bg.scroll = bg.selected;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                    bg.selected = (bg.selected + 1) % count;
                    if bg.selected >= bg.scroll + 10 {
                        bg.scroll = bg.selected.saturating_sub(9);
                    }
                }
                KeyCode::Char('-') | KeyCode::Char('_') => {
                    let next = bg.max_concurrent.saturating_sub(1).max(1);
                    bg.max_concurrent = next;
                    state.max_concurrent_subagents = next;
                    cmds.push(TuiCommand::SetMaxConcurrentSubagents(next));
                }
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    let next = (bg.max_concurrent + 1).min(64);
                    bg.max_concurrent = next;
                    state.max_concurrent_subagents = next;
                    cmds.push(TuiCommand::SetMaxConcurrentSubagents(next));
                }
                KeyCode::Char('p') => {
                    if let Some(item) = bg.items.get(bg.selected) {
                        cmds.push(TuiCommand::BackgroundPause(item.id.clone()));
                    }
                }
                KeyCode::Char('m') => {
                    if let Some(item) = bg.items.get_mut(bg.selected) {
                        let next_effort = next_effort_level(item.effort);
                        item.effort = next_effort;
                        cmds.push(TuiCommand::BackgroundCycleModel {
                            id: item.id.clone(),
                            model: None,
                            effort: Some(next_effort),
                        });
                    }
                }
                KeyCode::Char('x') => {
                    if let Some(item) = bg.items.get(bg.selected) {
                        cmds.push(TuiCommand::BackgroundStop(item.id.clone()));
                    }
                }
                KeyCode::Enter => {
                    if let Some(item) = bg.items.get(bg.selected) {
                        cmds.push(TuiCommand::BackgroundResume(item.id.clone()));
                        close = true;
                    }
                }
                _ => {}
            }
        }
        ActiveModal::ExitConfirmModal { selected, .. } => match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('3') => close = true,
            KeyCode::Up | KeyCode::Char('k') => {
                *selected = if *selected == 0 { 2 } else { *selected - 1 };
            }
            KeyCode::Down | KeyCode::Char('j') => {
                *selected = (*selected + 1) % 3;
            }
            KeyCode::Char('1') => {
                state.quit_exit = Some(TuiExit::Quit);
                state.should_quit = true;
                return vec![TuiCommand::QuitStopBackground];
            }
            KeyCode::Char('2') => {
                state.quit_exit = Some(TuiExit::Quit);
                state.should_quit = true;
                return vec![TuiCommand::Quit];
            }
            KeyCode::Enter => match *selected {
                0 => {
                    state.quit_exit = Some(TuiExit::Quit);
                    state.should_quit = true;
                    return vec![TuiCommand::QuitStopBackground];
                }
                1 => {
                    state.quit_exit = Some(TuiExit::Quit);
                    state.should_quit = true;
                    return vec![TuiCommand::Quit];
                }
                _ => close = true,
            },
            _ => {}
        },
    }

    if !close {
        state.active_modal = Some(modal);
    }
    cmds
}

fn adjust_config(state: &mut TuiState, row: usize, forward: bool) {
    match row {
        0 => {
            state.config.theme = if forward {
                state.config.theme.next()
            } else {
                state.config.theme.prev()
            };
        }
        1 => state.config.fast_mode = !state.config.fast_mode,
        2 => state.config.focus_mode = !state.config.focus_mode,
        3 => {
            if forward {
                state.config.scroll_speed = (state.config.scroll_speed + 1).min(12);
            } else {
                state.config.scroll_speed = state.config.scroll_speed.saturating_sub(1).max(1);
            }
        }
        4 => state.config.show_thinking = !state.config.show_thinking,
        5 => {
            state.config.output_style = if forward {
                state.config.output_style.next()
            } else {
                state.config.output_style.prev()
            };
        }
        6 => {
            state.config.keybindings_preset = if forward {
                state.config.keybindings_preset.next()
            } else {
                state.config.keybindings_preset.prev()
            };
        }
        7 => state.config.mouse_capture = !state.config.mouse_capture,
        _ => {}
    }
}

fn scroll_transcript(state: &mut TuiState, up: bool, amount: usize) {
    let max_scroll = state
        .total_rendered_lines
        .saturating_sub(state.last_viewport_height);
    if up {
        state.auto_scroll = false;
        state.scroll = state.scroll.saturating_sub(amount);
    } else {
        let next = state.scroll.saturating_add(amount).min(max_scroll);
        state.scroll = next;
        if next >= max_scroll {
            state.auto_scroll = true;
        }
    }
}
