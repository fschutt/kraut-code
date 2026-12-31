pub mod image_preview;
pub mod input;
pub mod modals;
pub mod render;
pub mod script;
pub mod term_ext;
pub mod theme;
pub mod view_model;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use input::{handle_key_event, handle_mouse_event, handle_mouse_event_redraw};
#[allow(unused_imports)]
pub use modals::render_modal;
#[allow(unused_imports)]
pub use render::{render_app, render_main_screen, render_trust_dialog};
#[allow(unused_imports)]
pub use theme::{Theme, ThemeId};
#[allow(unused_imports)]
pub use view_model::{
    ActiveModal, ApiErrorKind, ArchiveRow, BackgroundActionKind, BackgroundItem,
    BackgroundModalState, CheckpointItem, ClickRegion, ClickTarget, ContextStatItem,
    ContextStatKind, DiffLine, DiffLineKind, EffortLevelView, HelpTab, ItemStatus, KeyValueItem,
    KeybindingsPreset, OutputStyle, PermissionChoice, PermissionModeView, PermissionPromptState,
    PermissionRules, ProviderModelItem, SandboxModalTab, ScreenPhase, SessionItem, SlashItem,
    ToolRunStatus, TranscriptEntry, TrustScreenState, TuiCallback, TuiCommand, TuiEvent, TuiExit,
    TuiState, UiConfig, UsageStats, default_slash_commands, format_duration_compact,
    format_paused_rate_limit_line,
};

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, EventStream, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode,
};
use futures::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

/// Runs the Kraut Code v2 TUI with clean async channels.
///
/// The host sends [`TuiEvent`] updates on `event_rx` and receives user actions
/// as [`TuiCommand`] messages on `cmd_tx`. Terminal state (raw mode, alternate
/// screen) is always restored on exit. Mouse capture is deliberately disabled
/// so native terminal text selection and copy/paste work like Claude Code.
pub async fn run_tui_v2(
    mut state: TuiState,
    cmd_tx: mpsc::UnboundedSender<TuiCommand>,
    mut event_rx: mpsc::UnboundedReceiver<TuiEvent>,
) -> anyhow::Result<TuiExit> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    let pushed_kkp = term_ext::should_push_kitty_keyboard();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableFocusChange
    )?;
    if pushed_kkp {
        let _ = execute!(
            stdout,
            PushKeyboardEnhancementFlags(
                KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                    | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
            )
        );
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, &mut state, &cmd_tx, &mut event_rx).await;

    let _ = term_ext::write_progress(terminal.backend_mut(), term_ext::TermProgress::Clear);
    if pushed_kkp {
        let _ = execute!(terminal.backend_mut(), PopKeyboardEnhancementFlags);
    }
    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableBracketedPaste,
        DisableFocusChange,
        DisableMouseCapture
    );
    let _ = terminal.show_cursor();

    res
}

fn draw_sync(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut TuiState,
    img_cache: &mut image_preview::ImagePreviewCache,
) -> io::Result<()> {
    let _ = execute!(terminal.backend_mut(), BeginSynchronizedUpdate);
    let res = terminal
        .draw(|f| render::render_app_with_images(f, state, Some(img_cache)))
        .map(|_| ());
    let _ = execute!(terminal.backend_mut(), EndSynchronizedUpdate);
    res
}

fn schedule_missing_png_previews(
    img_cache: &mut image_preview::ImagePreviewCache,
    input: &str,
    img_tx: &mpsc::UnboundedSender<(PathBuf, Option<image::DynamicImage>)>,
) {
    for path in image_preview::extract_png_attachments(input) {
        if img_cache.contains(&path) || img_cache.is_failed(&path) || img_cache.is_in_flight(&path)
        {
            continue;
        }
        img_cache.mark_in_flight(path.clone());
        let tx = img_tx.clone();
        tokio::task::spawn_blocking(move || {
            let img = image_preview::load_png_file(&path);
            let _ = tx.send((path, img));
        });
    }
}

fn current_term_progress(state: &TuiState) -> term_ext::TermProgress {
    match state.active_modal.as_ref() {
        Some(ActiveModal::ApiErrorModal { .. }) => term_ext::TermProgress::Error,
        Some(ActiveModal::PermissionPromptModal(_)) => term_ext::TermProgress::Paused,
        Some(ActiveModal::ArchiveModal {
            progress: Some((done, total, _)),
            ..
        }) => {
            let pct = ((*done as u64).saturating_mul(100) / (*total as u64).max(1)).min(100) as u8;
            term_ext::TermProgress::Normal(pct)
        }
        _ if state.busy => term_ext::TermProgress::Indeterminate,
        _ => term_ext::TermProgress::Clear,
    }
}

async fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut TuiState,
    cmd_tx: &mpsc::UnboundedSender<TuiCommand>,
    event_rx: &mut mpsc::UnboundedReceiver<TuiEvent>,
) -> anyhow::Result<TuiExit> {
    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(80));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut active_mouse_capture = state.config.mouse_capture;
    if active_mouse_capture {
        let _ = execute!(terminal.backend_mut(), EnableMouseCapture);
    }
    let (clip_tx, mut clip_rx) = mpsc::unbounded_channel::<bool>();
    let mut clip_in_flight = false;
    let mut img_cache = image_preview::ImagePreviewCache::new();
    let (img_tx, mut img_rx) = mpsc::unbounded_channel::<(PathBuf, Option<image::DynamicImage>)>();
    let mut last_progress = term_ext::TermProgress::Clear;
    let mut focused = true;
    let mut was_busy = state.busy;

    schedule_missing_png_previews(&mut img_cache, &state.input, &img_tx);
    draw_sync(terminal, state, &mut img_cache)?;

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let mut needs_draw = false;
                if state.busy {
                    state.tick = state.tick.wrapping_add(1);
                    needs_draw = true;
                }
                if !state.busy
                    && !clip_in_flight
                    && state.phase == ScreenPhase::Main
                    && state
                        .last_clipboard_check
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
                {
                    let can_probe_clipboard = cfg!(any(target_os = "macos", target_os = "windows"))
                        || std::env::var_os("DISPLAY").is_some()
                        || std::env::var_os("WAYLAND_DISPLAY").is_some();
                    state.last_clipboard_check = Some(std::time::Instant::now());
                    if can_probe_clipboard {
                        clip_in_flight = true;
                        let tx = clip_tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let has_img = arboard::Clipboard::new()
                                .and_then(|mut cb| cb.get_image())
                                .is_ok();
                            let _ = tx.send(has_img);
                        });
                    }
                }
                if needs_draw {
                    draw_sync(terminal, state, &mut img_cache)?;
                }
            }
            Some(has_img) = clip_rx.recv() => {
                clip_in_flight = false;
                if state.clipboard_has_image != has_img {
                    state.clipboard_has_image = has_img;
                    draw_sync(terminal, state, &mut img_cache)?;
                }
            }
            Some((path, maybe_img)) = img_rx.recv() => {
                img_cache.finish_load(path, maybe_img);
                draw_sync(terminal, state, &mut img_cache)?;
            }
            maybe_ev = event_rx.recv() => {
                match maybe_ev {
                    Some(ev) => {
                        state.apply_event(ev);
                        // Drain any immediately queued events before redrawing.
                        while let Ok(next_ev) = event_rx.try_recv() {
                            state.apply_event(next_ev);
                        }
                        if state.should_quit {
                            return Ok(state.quit_exit.unwrap_or(TuiExit::Quit));
                        }
                        if state.config.mouse_capture != active_mouse_capture {
                            active_mouse_capture = state.config.mouse_capture;
                            if active_mouse_capture {
                                let _ = execute!(terminal.backend_mut(), EnableMouseCapture);
                            } else {
                                let _ = execute!(terminal.backend_mut(), DisableMouseCapture);
                            }
                        }
                        let next_progress = current_term_progress(state);
                        if next_progress != last_progress {
                            last_progress = next_progress;
                            let _ = term_ext::write_progress(terminal.backend_mut(), next_progress);
                        }
                        if was_busy && !state.busy && !focused {
                            let _ = term_ext::write_notification(
                                terminal.backend_mut(),
                                "Kraut Code",
                                "Turn finished",
                            );
                        }
                        was_busy = state.busy;
                        schedule_missing_png_previews(&mut img_cache, &state.input, &img_tx);
                        draw_sync(terminal, state, &mut img_cache)?;
                    }
                    None => {
                        return Ok(TuiExit::ChannelClosed);
                    }
                }
            }
            maybe_term = events.next() => {
                match maybe_term {
                    Some(Ok(Event::Key(key))) => {
                        let cmds = handle_key_event(state, key);
                        for cmd in cmds {
                            let _ = cmd_tx.send(cmd);
                        }
                        if state.should_quit {
                            return Ok(state.quit_exit.unwrap_or(TuiExit::Quit));
                        }
                        if state.config.mouse_capture != active_mouse_capture {
                            active_mouse_capture = state.config.mouse_capture;
                            if active_mouse_capture {
                                let _ = execute!(terminal.backend_mut(), EnableMouseCapture);
                            } else {
                                let _ = execute!(terminal.backend_mut(), DisableMouseCapture);
                            }
                        }
                        schedule_missing_png_previews(&mut img_cache, &state.input, &img_tx);
                        draw_sync(terminal, state, &mut img_cache)?;
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        let (cmds, needs_redraw) = handle_mouse_event_redraw(state, mouse);
                        for cmd in cmds {
                            let _ = cmd_tx.send(cmd);
                        }
                        if state.should_quit {
                            return Ok(state.quit_exit.unwrap_or(TuiExit::Quit));
                        }
                        if needs_redraw {
                            draw_sync(terminal, state, &mut img_cache)?;
                        }
                    }
                    Some(Ok(Event::Paste(text))) => {
                        handle_paste_event(state, &text);
                        schedule_missing_png_previews(&mut img_cache, &state.input, &img_tx);
                        draw_sync(terminal, state, &mut img_cache)?;
                    }
                    Some(Ok(Event::FocusGained)) => {
                        focused = true;
                    }
                    Some(Ok(Event::FocusLost)) => {
                        focused = false;
                    }
                    Some(Ok(Event::Resize(_, _))) => {
                        let _ = terminal.clear();
                        draw_sync(terminal, state, &mut img_cache)?;
                    }
                    Some(Err(err)) => {
                        return Err(err.into());
                    }
                    None => {
                        return Ok(TuiExit::Quit);
                    }
                }
            }
        }
    }
}

pub(crate) fn handle_paste_event(state: &mut TuiState, text: &str) {
    let single_line = text.replace(['\r', '\n'], "");
    match &mut state.phase {
        view_model::ScreenPhase::SandboxConfig {
            editing: Some((_, buf)),
            ..
        } => {
            buf.push_str(&single_line);
            return;
        }
        view_model::ScreenPhase::SandboxConfig { .. } | view_model::ScreenPhase::TrustDialog => {
            return;
        }
        view_model::ScreenPhase::Main => {}
    }
    if let Some(modal) = &mut state.active_modal {
        match modal {
            view_model::ActiveModal::ApiErrorModal {
                key_input,
                entering_key,
                ..
            } if *entering_key => {
                key_input.push_str(single_line.trim());
            }
            view_model::ActiveModal::ModelPicker { filter, .. }
            | view_model::ActiveModal::ResumePicker { filter, .. }
            | view_model::ActiveModal::ListInspectorModal { filter, .. } => {
                filter.push_str(&single_line);
            }
            view_model::ActiveModal::BtwOverlay {
                question,
                submitted,
                ..
            } if !*submitted => {
                question.push_str(&single_line);
            }
            view_model::ActiveModal::SandboxModal {
                editing: Some((_, buf)),
                ..
            } => {
                buf.push_str(&single_line);
            }
            _ => {}
        }
        return;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if let Some(dropped) = normalize_dropped_path(&normalized) {
        let formatted = format!("@{dropped} ");
        state.replace_selection_or_insert_str(&formatted);
        return;
    }
    state.replace_selection_or_insert_str(&normalized);
}

/// Parse a terminal drag-and-drop paste payload into a clean existing filesystem path.
/// Handles `file://` URIs, surrounding single/double quotes, and backslash-escaped spaces.
pub(crate) fn normalize_dropped_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\n') {
        return None;
    }
    let unquoted = if trimmed.len() >= 2
        && ((trimmed.starts_with('\'') && trimmed.ends_with('\''))
            || (trimmed.starts_with('"') && trimmed.ends_with('"')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let candidate = if let Some(rest) = unquoted.strip_prefix("file://") {
        let decoded = rest.replace("%20", " ");
        // Handle Windows file:///C:/... URIs by stripping the leading slash before drive letter.
        if cfg!(windows) && decoded.starts_with('/') && decoded.as_bytes().get(2) == Some(&b':') {
            decoded[1..].to_string()
        } else {
            decoded
        }
    } else if cfg!(unix) {
        // Unescape shell-escaped spaces/specials emitted by macOS Terminal / iTerm2 / GNOME Terminal.
        let mut buf = String::with_capacity(unquoted.len());
        let mut chars = unquoted.chars();
        while let Some(c) = chars.next() {
            if c == '\\'
                && let Some(next) = chars.next()
            {
                buf.push(next);
            } else {
                buf.push(c);
            }
        }
        buf
    } else {
        // On Windows, backslashes are path separators — do not unescape them.
        unquoted.to_string()
    };
    let p = std::path::Path::new(&candidate);
    (p.is_absolute() && p.exists()).then_some(candidate)
}
