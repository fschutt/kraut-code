use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn buffer_to_string(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let area = buf.area;
    let mut out = String::new();
    for y in 0..area.height {
        for x in 0..area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn render_to_string(state: &mut TuiState, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render_app(f, state)).unwrap();
    buffer_to_string(&terminal)
}

fn sample_state(show_trust: bool) -> TuiState {
    let mut s = TuiState::new(
        "/Users/fschutt/Development/kraut-code",
        "~/Development/kraut-code",
        "Sonnet 4.6",
        "Anthropic",
        show_trust,
    );
    s.effort = EffortLevelView::XHigh;
    s.mode = PermissionModeView::BypassPermissions;
    s.models = vec![
        ProviderModelItem {
            provider: "anthropic".into(),
            model_id: "claude-sonnet-4-6".into(),
            display_name: "Sonnet 4.6".into(),
            authenticated: true,
            context_window: Some("200k".into()),
            pricing: Some("$3/$15".into()),
            description: None,
        },
        ProviderModelItem {
            provider: "anthropic".into(),
            model_id: "claude-opus-4-6".into(),
            display_name: "Opus 4.6".into(),
            authenticated: true,
            context_window: Some("200k".into()),
            pricing: Some("$15/$75".into()),
            description: None,
        },
        ProviderModelItem {
            provider: "openai".into(),
            model_id: "gpt-5".into(),
            display_name: "GPT-5".into(),
            authenticated: false,
            context_window: Some("128k".into()),
            pricing: None,
            description: None,
        },
    ];
    s
}

#[test]
fn trust_dialog_renders_at_88x24_and_120x40() {
    for (w, h) in [(88, 24), (120, 40)] {
        let mut s = sample_state(true);
        let screen = render_to_string(&mut s, w, h);
        assert!(
            screen.contains("Trust this folder?"),
            "missing title at {w}x{h}"
        );
        assert!(
            screen.contains("/Users/fschutt/Development/kraut-code"),
            "missing path at {w}x{h}"
        );
        assert!(
            screen.contains("Files here can run code without asking."),
            "missing warning at {w}x{h}"
        );
        assert!(
            screen.contains("❯ No, exit"),
            "default selection should be No, exit"
        );
        assert!(screen.contains("Yes, I trust this folder"));
        assert!(screen.contains("enter to confirm · esc to cancel"));
    }
}

#[test]
fn main_screen_renders_cleanly_at_88x24_and_120x40() {
    for (w, h) in [(88, 24), (120, 40)] {
        let mut s = sample_state(false);
        s.entries
            .push(TranscriptEntry::User("Explain this repo".into()));
        s.entries.push(TranscriptEntry::Assistant(
            "This is **Kraut Code**, a fast Rust coding agent with `ratatui`.".into(),
        ));
        s.entries.push(TranscriptEntry::Tool {
            name: "Read".into(),
            summary: "Cargo.toml".into(),
            output: Some("42 lines".into()),
            status: ToolRunStatus::Done,
            diff: DiffLine::parse_unified("@@ -1,2 +1,2 @@\n-old\n+new"),
        });

        let screen = render_to_string(&mut s, w, h);
        assert!(
            screen.contains("Kraut Code v"),
            "missing app name at {w}x{h}"
        );
        assert!(
            screen.contains("Sonnet 4.6 with xhigh effort · Anthropic"),
            "missing model/effort header at {w}x{h}"
        );
        assert!(screen.contains("~/Development/kraut-code"));
        assert!(
            screen.contains("◉ xhigh · /effort"),
            "missing effort badge at {w}x{h}"
        );
        assert!(
            screen.contains("⏵⏵ bypass permissions on (shift+tab to cycle)"),
            "missing footer mode line at {w}x{h}"
        );
        assert!(
            screen.contains("────────────────────"),
            "missing horizontal rule"
        );
    }
}

#[test]
fn slash_popup_renders_at_88x24_and_120x40() {
    for (w, h) in [(88, 24), (120, 40)] {
        let mut s = sample_state(false);
        s.set_input("/m".into());
        assert!(s.is_slash_popup_open());
        let screen = render_to_string(&mut s, w, h);
        assert!(
            screen.contains("Commands"),
            "missing popup title at {w}x{h}"
        );
        assert!(screen.contains("/model"), "missing /model match at {w}x{h}");
        assert!(screen.contains("/mcp"), "missing /mcp match at {w}x{h}");
    }
}

#[test]
fn model_picker_renders_at_88x24_and_120x40() {
    for (w, h) in [(88, 24), (120, 40)] {
        let mut s = sample_state(false);
        s.active_modal = Some(ActiveModal::ModelPicker {
            filter: String::new(),
            selected: 0,
            scroll: 0,
        });
        let screen = render_to_string(&mut s, w, h);
        assert!(screen.contains("Select Model"), "missing title at {w}x{h}");
        assert!(
            screen.contains("ANTHROPIC"),
            "missing anthropic group at {w}x{h}"
        );
        assert!(screen.contains("OPENAI"), "missing openai group at {w}x{h}");
        assert!(screen.contains("●"), "missing connected dot");
        assert!(screen.contains("○"), "missing disconnected dot");
        assert!(screen.contains("Sonnet 4.6"));
        assert!(screen.contains("GPT-5"));
    }
}

#[test]
fn all_14_modals_render_without_panic() {
    let modals = vec![
        ActiveModal::ModelPicker {
            filter: "son".into(),
            selected: 0,
            scroll: 0,
        },
        ActiveModal::EffortPicker { selected: 3 },
        ActiveModal::PermissionsModal {
            tab: 0,
            selected: 0,
            scroll: 0,
        },
        ActiveModal::PermissionsModal {
            tab: 1,
            selected: 0,
            scroll: 0,
        },
        ActiveModal::ResumePicker {
            filter: String::new(),
            selected: 0,
            scroll: 0,
        },
        ActiveModal::ContextModal { scroll: 0 },
        ActiveModal::DiffModal {
            title: "Git Diff".into(),
            lines: DiffLine::parse_unified("diff --git a/a b/a\n@@ -1 +1 @@\n-foo\n+bar"),
            scroll: 0,
        },
        ActiveModal::RewindPicker {
            selected: 0,
            scroll: 0,
        },
        ActiveModal::ConfigModal { selected: 0 },
        ActiveModal::ThemePicker {
            selected: 0,
            original_theme: ThemeId::Kraut,
        },
        ActiveModal::HelpModal {
            tab: HelpTab::SlashCommands,
            scroll: 0,
        },
        ActiveModal::UsageModal,
        ActiveModal::ListInspectorModal {
            title: "MCP Servers".into(),
            subtitle: Some("Configured servers".into()),
            items: vec![KeyValueItem::new("filesystem", "connected").with_status(ItemStatus::Ok)],
            filter: String::new(),
            selected: 0,
            scroll: 0,
        },
        ActiveModal::PermissionPromptModal(PermissionPromptState {
            id: "p1".into(),
            tool_name: "Bash".into(),
            summary: "cargo test".into(),
            diff: vec![],
            selected: 0,
        }),
        ActiveModal::BtwOverlay {
            question: "What does this flag do?".into(),
            answer: "It skips prompts.".into(),
            streaming: false,
            submitted: true,
        },
    ];

    let mut s = sample_state(false);
    s.context_stats = vec![
        ContextStatItem {
            label: "System".into(),
            tokens: 4_200,
            kind: ContextStatKind::System,
        },
        ContextStatItem {
            label: "Messages".into(),
            tokens: 12_800,
            kind: ContextStatKind::Messages,
        },
        ContextStatItem {
            label: "Free".into(),
            tokens: 183_000,
            kind: ContextStatKind::Free,
        },
    ];
    s.sessions = vec![SessionItem {
        id: "sess-1".into(),
        title: "Refactor TUI".into(),
        preview: "Let's redesign the interface…".into(),
        message_count: 14,
        updated_at: "2m ago".into(),
        cwd: "~/Development/kraut-code".into(),
        model: Some("Sonnet 4.6".into()),
    }];
    s.checkpoints = vec![CheckpointItem {
        id: "cp-1".into(),
        turn_index: 3,
        label: "Before modal edits".into(),
        timestamp: "14:05".into(),
        files_changed: vec!["src/tui_v2/mod.rs".into()],
        summary: "Updated layout constraints".into(),
    }];

    for theme_id in ThemeId::ALL {
        s.config.theme = *theme_id;
        for modal in &modals {
            s.active_modal = Some(modal.clone());
            let small = render_to_string(&mut s, 88, 24);
            let large = render_to_string(&mut s, 120, 40);
            let is_half_popover = matches!(
                modal,
                ActiveModal::EffortPicker { .. }
                    | ActiveModal::RunNetworkModal { .. }
                    | ActiveModal::AzciActionModal { .. }
                    | ActiveModal::BackgroundModal(_)
                    | ActiveModal::ExitConfirmModal { .. }
            );
            if is_half_popover {
                assert!(
                    small.contains("───"),
                    "half-popover {modal:?} did not render top rule at 88x24 ({theme_id:?})"
                );
                assert!(
                    large.contains("───"),
                    "half-popover {modal:?} did not render top rule at 120x40 ({theme_id:?})"
                );
            } else {
                assert!(
                    small.contains('╭') && small.contains('╰'),
                    "modal {modal:?} did not render border at 88x24 ({theme_id:?})"
                );
                assert!(
                    large.contains('╭') && large.contains('╰'),
                    "modal {modal:?} did not render border at 120x40 ({theme_id:?})"
                );
            }
        }
    }
}

#[test]
fn input_shift_tab_cycles_mode_and_theme_preview_reverts_on_esc() {
    let mut s = sample_state(false);
    s.mode = PermissionModeView::Manual;

    let cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    assert_eq!(s.mode, PermissionModeView::AcceptEdits);
    assert_eq!(
        cmds,
        vec![TuiCommand::SetPermissionMode(
            PermissionModeView::AcceptEdits
        )]
    );

    // Open ThemePicker, move down to preview Dark, then Esc to revert to Kraut
    s.config.theme = ThemeId::Kraut;
    s.active_modal = Some(ActiveModal::ThemePicker {
        selected: 0,
        original_theme: ThemeId::Kraut,
    });
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(s.config.theme, ThemeId::Dark);
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(s.config.theme, ThemeId::Kraut);
    assert!(s.active_modal.is_none());
}

#[test]
fn header_is_clean_without_braille_mascot() {
    let mut s = sample_state(false);
    let backend = TestBackend::new(88, 28);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render_app(f, &mut s)).unwrap();
    let screen = buffer_to_string(&terminal);
    assert!(screen.contains("Kraut Code"));
    assert!(
        !screen
            .chars()
            .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)),
        "expected no Braille mascot in main header"
    );
}

#[test]
fn mascot_header_is_opt_in_and_renders_side_by_side_when_enabled() {
    let mut s = sample_state(false);
    assert!(!s.show_mascot);
    let default_screen = render_to_string(&mut s, 88, 28);
    assert!(
        !default_screen.chars().any(|c| matches!(c, '▀' | '▄' | '█')),
        "expected no half-block mascot when show_mascot is false"
    );

    s.apply_event(TuiEvent::SetShowMascot(true));
    assert!(s.show_mascot);
    let backend = TestBackend::new(88, 28);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render_app(f, &mut s)).unwrap();
    let screen = buffer_to_string(&terminal);
    assert!(screen.contains("Kraut Code v"));
    assert!(screen.contains("Sonnet 4.6 with xhigh effort · Anthropic"));
    assert!(screen.contains("~/Development/kraut-code"));
    assert!(
        screen.lines().any(|line| line.contains("Kraut Code v")
            && line.chars().any(|c| matches!(c, '▀' | '▄' | '█'))),
        "expected Our Lady half-block mascot side-by-side with Kraut Code header"
    );

    s.apply_event(TuiEvent::SetShowMascot(false));
    let off_screen = render_to_string(&mut s, 88, 28);
    assert!(
        !off_screen.chars().any(|c| matches!(c, '▀' | '▄' | '█')),
        "expected mascot removed after toggling off"
    );
}

#[test]
fn welcome_header_scrolls_away_during_active_coding() {
    let mut s = sample_state(false);
    for i in 0..30 {
        s.entries
            .push(TranscriptEntry::User(format!("Question {i}")));
        s.entries
            .push(TranscriptEntry::Assistant(format!("Answer {i}")));
    }
    let screen = render_to_string(&mut s, 90, 22);
    assert!(
        !screen.contains("Kraut Code v"),
        "expected welcome header to scroll off-screen during active coding"
    );
    assert!(
        screen.contains("Answer 29"),
        "expected latest turn to stay visible at bottom"
    );
}

#[test]
fn about_modal_renders_ourlady_mascot_and_sha384() {
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::AboutModal);
    let backend = TestBackend::new(100, 28);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render_app(f, &mut s)).unwrap();
    let screen = buffer_to_string(&terminal);
    let buf = terminal.backend().buffer();
    let has_marian_pixel = (0..buf.area.width)
        .flat_map(|x| (0..buf.area.height).map(move |y| (x, y)))
        .any(|(x, y)| {
            let sym = buf[(x, y)].symbol();
            matches!(sym, "▀" | "▄" | "█")
                && matches!(
                    buf[(x, y)].fg,
                    ratatui::style::Color::Rgb(52, 92, 146)
                        | ratatui::style::Color::Rgb(96, 168, 240)
                        | ratatui::style::Color::Rgb(184, 226, 255)
                )
        });
    assert!(
        has_marian_pixel,
        "missing truecolor Our Lady half-block pixel art in AboutModal"
    );
    assert!(screen.contains("About Kraut Code"));
    assert!(screen.contains("SHA-384"));
    assert!(screen.contains("Suite 4 -> Suite 3"));
}

#[test]
fn qr_pairing_modal_renders_azrv2_offer_and_sas_code() {
    let offer = kraut_core::generate_pairing_offer("node-demo").expect("offer");
    let text = offer.to_text();
    let qr = kraut_core::QrCode::encode(text.as_bytes()).expect("qr");
    let qr_lines = kraut_core::render_qr_half_blocks(&qr);
    let sas = kraut_core::format_code(kraut_core::confirmation_code(
        &offer.secret,
        &offer.ticket,
        "pending-phone",
    ));
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::QrPairingModal {
        offer_text: text,
        sas_code: sas.clone(),
        alpn: kraut_core::COMPANION_ALPN.to_string(),
        qr_lines,
        status: "No relay (direct LAN iroh).".into(),
    });
    let screen = render_to_string(&mut s, 110, 36);
    assert!(screen.contains("Pair Device"));
    assert!(screen.contains(&sas));
    assert!(screen.contains("azrv2:"));
    assert!(screen.contains('█'));
}

#[test]
fn sanitize_tui_line_expands_tabs_and_strips_control_chars() {
    let raw = "1\t[workspace]\r\n\x07";
    let clean = crate::tui_v2::render::sanitize_tui_line(raw);
    assert_eq!(clean, "1    [workspace]");
    assert_eq!(crate::tui_v2::theme::rgb_to_ansi256(0, 0, 0), 16);
    assert_eq!(crate::tui_v2::theme::rgb_to_ansi256(255, 255, 255), 231);
}

#[test]
fn help_docs_tab_renders_markdown_and_switches_topics() {
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::HelpModal {
        tab: HelpTab::Docs,
        scroll: 0,
    });
    let screen1 = render_to_string(&mut s, 100, 30);
    assert!(screen1.contains("Getting Started"));
    assert!(screen1.contains("krautcode.app/install.sh"));

    // Press '6' to jump straight to Updates & PQC docs.
    handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('6'), KeyModifiers::NONE),
    );
    let screen6 = render_to_string(&mut s, 100, 30);
    assert!(screen6.contains("Updates, SHA-384 & PQC Signing"));
    assert!(screen6.contains("kraut update --check"));

    // Scroll down to verify the PQC section is reachable across pages.
    let mut saw_suite4 = screen6.contains("Suite 4");
    for _ in 0..3 {
        if saw_suite4 {
            break;
        }
        handle_key_event(&mut s, KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        saw_suite4 = render_to_string(&mut s, 100, 30).contains("Suite 4");
    }
    assert!(
        saw_suite4,
        "expected Suite 4 to appear in Updates & PQC docs"
    );
}

#[test]
fn api_error_modal_classifies_and_saves_key() {
    assert_eq!(
        ApiErrorKind::classify("API error 401 (anthropic): invalid x-api-key"),
        ApiErrorKind::Auth
    );
    assert_eq!(
        ApiErrorKind::classify("API error 429 (openai): rate limit exceeded"),
        ApiErrorKind::RateLimit
    );
    assert_eq!(
        ApiErrorKind::classify("API error 402: insufficient credits"),
        ApiErrorKind::Billing
    );

    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::ApiErrorModal {
        kind: ApiErrorKind::Auth,
        provider: "openai".into(),
        message: "API error 401: invalid x-api-key".into(),
        warnings: vec!["Plaintext key found: file:~/.config/kraut/key".into()],
        selected: 0,
        key_input: String::new(),
        entering_key: false,
    });
    let screen = render_to_string(&mut s, 88, 24);
    assert!(screen.contains("Authentication / API Key Required"));
    assert!(screen.contains("Paste new API token"));
    assert!(screen.contains("Manage keys (/keys)"));
    assert!(screen.contains("Plaintext key found"));

    // Enter opens masked key input; pasting an sk-ant- key auto-routes to anthropic!
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    for c in "sk-ant-test-123456".chars() {
        let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    let key_screen = render_to_string(&mut s, 88, 24);
    assert!(key_screen.contains("Detected: anthropic"));
    let cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        cmds,
        vec![TuiCommand::SaveApiKey {
            provider: "anthropic".into(),
            key: "sk-ant-test-123456".into(),
        }]
    );
    assert!(s.active_modal.is_none());
}

#[test]
fn slash_popup_resizes_cleanly_across_window_sizes() {
    let mut s = sample_state(false);
    s.set_input("/".to_string());
    assert!(s.is_slash_popup_open());

    let mut popup_widths = Vec::new();
    for (w, h) in [(120, 40), (80, 24), (40, 12)] {
        let screen = render_to_string(&mut s, w, h);
        assert!(
            screen.contains("Commands"),
            "missing slash popup at {w}x{h}"
        );
        let top_line = screen
            .lines()
            .find(|l| l.contains('╭') && l.contains("Commands") && l.contains('╮'))
            .unwrap_or_else(|| panic!("missing bordered popup top at {w}x{h}"));
        let start = top_line.find('╭').unwrap();
        let end = top_line.find('╮').unwrap();
        let width = top_line[start..end + '╮'.len_utf8()].chars().count();
        assert!(
            width <= w as usize,
            "popup width {width} exceeds terminal width {w}"
        );
        popup_widths.push(width);
        if h >= 24 {
            assert!(
                screen.contains("Kraut Code"),
                "popup overwrote header title at {w}x{h}"
            );
        }
        for line in screen.lines() {
            assert_eq!(
                line.chars().count(),
                w as usize,
                "rendered line overflowed terminal width {w}"
            );
        }
    }
    assert!(
        popup_widths[0] > popup_widths[1] && popup_widths[1] > popup_widths[2],
        "expected popup width to shrink across resizes, got {popup_widths:?}"
    );

    // Tiny window must not panic or overflow buffer width.
    let tiny = render_to_string(&mut s, 20, 10);
    for line in tiny.lines() {
        assert_eq!(line.chars().count(), 20);
    }
}

#[test]
fn handle_paste_event_strips_newlines_for_key_and_keeps_multiline_for_prompt() {
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::ApiErrorModal {
        kind: ApiErrorKind::Auth,
        provider: "anthropic".into(),
        message: "401".into(),
        warnings: Vec::new(),
        selected: 0,
        key_input: String::new(),
        entering_key: true,
    });
    handle_paste_event(&mut s, "  sk-ant-paste123\r\n");
    match s.active_modal {
        Some(ActiveModal::ApiErrorModal { ref key_input, .. }) => {
            assert_eq!(key_input, "sk-ant-paste123");
        }
        other => panic!("expected ApiErrorModal, got {other:?}"),
    }

    s.active_modal = None;
    s.set_input(String::new());
    handle_paste_event(&mut s, "line one\r\nline two\nline three");
    assert_eq!(s.input, "line one\nline two\nline three");
}

#[test]
fn search_payments_modal_renders_and_emits_provider_choice() {
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::SearchPaymentsModal {
        provider: "brave".into(),
        brave_key_status: "unset".into(),
        x402_enabled: false,
        cdp_url: "http://127.0.0.1:9222".into(),
        rag_adapter_count: 0,
        selected: 1,
    });
    let screen = render_to_string(&mut s, 88, 24);
    assert!(screen.contains("Search & Agentic Payments"));
    assert!(screen.contains("Brave Search (default) ●"));
    assert!(screen.contains("Brave x402 (agentic payments)"));
    assert!(screen.contains("$0.005/query USDC on Base"));

    let cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        cmds,
        vec![TuiCommand::SelectSearchProvider("brave-x402".into())]
    );
    assert!(s.active_modal.is_none());

    // Pressing '5' opens Brave keyring key input directly.
    s.active_modal = Some(ActiveModal::SearchPaymentsModal {
        provider: "brave".into(),
        brave_key_status: "unset".into(),
        x402_enabled: false,
        cdp_url: "http://127.0.0.1:9222".into(),
        rag_adapter_count: 0,
        selected: 0,
    });
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE),
    );
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::ApiErrorModal {
            ref provider,
            entering_key: true,
            ..
        }) if provider == "brave"
    ));
}

#[test]
fn archive_modal_toggles_checkboxes_renders_sizes_and_emits_command() {
    use crate::tui_v2::view_model::ArchiveRow;

    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::ArchiveModal {
        rows: vec![
            ArchiveRow {
                id: "sess-big".into(),
                source_label: "claude".into(),
                title: "Big image session".into(),
                modified_date: "2026-03-10".into(),
                size_bytes: 8_000_000,
                size_label: "7.6 MB".into(),
                pct_share: 80,
                selected_for_archive: false,
            },
            ArchiveRow {
                id: "sess-small".into(),
                source_label: "gemini".into(),
                title: "Quick fix".into(),
                modified_date: "2026-11-22".into(),
                size_bytes: 2_000_000,
                size_label: "1.9 MB".into(),
                pct_share: 20,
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
    let screen = render_to_string(&mut s, 94, 24);
    assert!(screen.contains("Session Archive & Disk Usage"));
    assert!(screen.contains("2026-03-10"));
    assert!(screen.contains("7.6 MB"));
    assert!(screen.contains("80%"));
    assert!(screen.contains("Big image session"));
    assert!(screen.contains("From: [YYYY-MM-DD]"));

    // Filter to before June 2026 via 't' -> typing "2026-06-01" -> Enter.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE),
    );
    for c in "2026-06-01".chars() {
        let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let filtered_screen = render_to_string(&mut s, 94, 24);
    assert!(filtered_screen.contains("Big image session"));
    assert!(!filtered_screen.contains("Quick fix"));

    // Clear date filter via 'c' so both rows appear again.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
    );

    // Enter with nothing selected keeps modal open and shows hint.
    let empty_cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(empty_cmds.is_empty());
    assert!(s.active_modal.is_some());

    // Space toggles first row, Enter emits ArchiveSessions(["sess-big"]) and renders progress bar.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE),
    );
    let cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        cmds,
        vec![TuiCommand::ArchiveSessions(vec!["sess-big".into()])]
    );
    let prog_screen = render_to_string(&mut s, 94, 24);
    assert!(prog_screen.contains("(0/1)"));

    // 'a' toggles all rows on then off.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
    );
    let all_cmds = handle_key_event(&mut s, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        all_cmds,
        vec![TuiCommand::ArchiveSessions(vec![
            "sess-big".into(),
            "sess-small".into()
        ])]
    );
}

#[test]
fn ctrl_c_clears_draft_first_then_quits_and_busy_interrupts_first() {
    let mut s = sample_state(false);
    s.set_input("long draft prompt".to_string());

    // First Ctrl+C while idle with draft clears input and warns instead of quitting.
    let cmds1 = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert!(cmds1.is_empty());
    assert!(s.input.is_empty());
    assert!(!s.should_quit);
    assert!(
        s.status_message
            .as_deref()
            .is_some_and(|m| m.contains("Ctrl+C again"))
    );

    // Second Ctrl+C immediately quits cleanly.
    let cmds2 = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert_eq!(cmds2, vec![TuiCommand::Quit]);
    assert!(s.should_quit);

    // Busy: first Ctrl+C interrupts, second quits.
    let mut busy = sample_state(false);
    busy.busy = true;
    let b1 = handle_key_event(
        &mut busy,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert_eq!(b1, vec![TuiCommand::InterruptTurn]);
    assert!(!busy.should_quit);
    let b2 = handle_key_event(
        &mut busy,
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    );
    assert_eq!(b2, vec![TuiCommand::Quit]);
    assert!(busy.should_quit);
}

#[test]
fn drag_and_drop_file_paths_unescape_and_attach_cleanly() {
    let dir = std::env::temp_dir().join(format!("kraut dnd test {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("my notes.md");
    std::fs::write(&file, "# Hello\n").unwrap();

    let quoted = format!("'{}'", file.display());
    assert_eq!(
        crate::tui_v2::normalize_dropped_path(&quoted).as_deref(),
        Some(file.to_string_lossy().as_ref())
    );
    let uri = if cfg!(windows) {
        format!(
            "file:///{}",
            file.display()
                .to_string()
                .replace('\\', "/")
                .replace(' ', "%20")
        )
    } else {
        format!("file://{}", file.display().to_string().replace(' ', "%20"))
    };
    let uri_out = crate::tui_v2::normalize_dropped_path(&uri).expect("file:// URI should resolve");
    assert!(uri_out.ends_with("my notes.md"));
    assert!(crate::tui_v2::normalize_dropped_path("just normal text").is_none());

    let drop_payload = if cfg!(unix) {
        let escaped = file.display().to_string().replace(' ', "\\ ");
        assert_eq!(
            crate::tui_v2::normalize_dropped_path(&escaped).as_deref(),
            Some(file.to_string_lossy().as_ref())
        );
        escaped
    } else {
        quoted
    };
    let mut s = sample_state(false);
    handle_paste_event(&mut s, &drop_payload);
    assert_eq!(s.input, format!("@{} ", file.display()));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn btw_overlay_renders_markdown_without_raw_heading_hashes() {
    let mut s = sample_state(false);
    s.active_modal = Some(ActiveModal::BtwOverlay {
        question: "How does sandboxing work?".into(),
        answer: "## Summary\n- Seatbelt hides `~/.ssh`".into(),
        streaming: false,
        submitted: true,
    });
    let screen = render_to_string(&mut s, 90, 22);
    assert!(screen.contains("Summary"));
    assert!(screen.contains("Seatbelt hides"));
    assert!(!screen.contains("## Summary"));
}

#[test]
fn provider_colors_are_distinct_across_themes() {
    use std::collections::HashSet;
    for id in [ThemeId::Kraut, ThemeId::Light, ThemeId::Ansi] {
        let t = id.palette();
        let colors: HashSet<_> = [
            "anthropic",
            "openai",
            "google",
            "openrouter",
            "groq",
            "deepseek",
        ]
        .into_iter()
        .map(|p| format!("{:?}", t.provider_color(p)))
        .collect();
        assert_eq!(
            colors.len(),
            6,
            "expected distinct provider colors for {id}"
        );
    }
    // Custom unknown providers remain deterministic.
    let t = ThemeId::Kraut.palette();
    assert_eq!(
        t.provider_color("my-custom-vllm"),
        t.provider_color("my-custom-vllm")
    );
}

#[test]
fn usage_modal_renders_provider_colors_bar_and_model_breakdown() {
    use kraut_core::{ModelUsageTotals, UsageSummary};
    let mut s = sample_state(false);
    s.usage_summary = UsageSummary {
        total_turns: 4,
        unique_sessions: 2,
        total_input_tokens: 1_000,
        total_output_tokens: 500,
        total_cost_usd: 1.00,
        today_cost_usd: 1.00,
        today_tokens: 1_500,
        last_7d_cost_usd: 1.00,
        last_7d_tokens: 1_500,
        this_month_cost_usd: 1.00,
        this_month_tokens: 1_500,
        by_provider: vec![
            ModelUsageTotals {
                provider: "anthropic".into(),
                turns: 3,
                input_tokens: 750,
                output_tokens: 350,
                cost_usd: 0.75,
                ..Default::default()
            },
            ModelUsageTotals {
                provider: "openai".into(),
                turns: 1,
                input_tokens: 250,
                output_tokens: 150,
                cost_usd: 0.25,
                ..Default::default()
            },
        ],
        by_model: vec![
            ModelUsageTotals {
                provider: "anthropic".into(),
                model: "claude-sonnet-4-6".into(),
                turns: 3,
                input_tokens: 750,
                output_tokens: 350,
                cost_usd: 0.75,
                ..Default::default()
            },
            ModelUsageTotals {
                provider: "openai".into(),
                model: "gpt-5.4".into(),
                turns: 1,
                input_tokens: 250,
                output_tokens: 150,
                cost_usd: 0.25,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    s.active_modal = Some(ActiveModal::UsageModal);

    let backend = TestBackend::new(100, 32);
    let mut term = Terminal::new(backend).unwrap();
    term.draw(|f| render_app(f, &mut s)).unwrap();
    let buf = term.backend().buffer();

    let theme = s.theme();
    let ant_color = theme.provider_color("anthropic");
    let oai_color = theme.provider_color("openai");
    let mut saw_ant_bar = false;
    let mut saw_oai_bar = false;
    let mut text = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            if let Some(cell) = buf.cell((x, y)) {
                let sym = cell.symbol();
                if sym == "█" {
                    if cell.fg == ant_color {
                        saw_ant_bar = true;
                    }
                    if cell.fg == oai_color {
                        saw_oai_bar = true;
                    }
                }
                text.push_str(sym);
            }
        }
        text.push('\n');
    }

    assert!(saw_ant_bar, "expected anthropic-colored bar segment");
    assert!(saw_oai_bar, "expected openai-colored bar segment");
    assert!(text.contains("By Provider"));
    assert!(text.contains("By Model"));
    assert!(text.contains("anthropic:claude-sonnet-4-6"));
    assert!(text.contains("openai:gpt-5.4"));
    assert!(text.contains("75.0%"));
    assert!(text.contains("25.0%"));
}

#[test]
fn markdown_hanging_indent_and_tight_list_spacing() {
    let mut s = sample_state(false);
    s.config.focus_mode = true;
    s.entries.push(TranscriptEntry::Assistant(
        "- **Core dependencies**: Tokio, Ratatui, Clap, Reqwest, and multiple Azul packages for desktop and cloud features\n\n- **Release profile**: thin LTO and stripping\n\n1. First item that wraps cleanly across narrow terminal width columns"
            .into(),
    ));
    let screen = render_to_string(&mut s, 60, 20);
    let lines: Vec<&str> = screen.lines().collect();

    let bullet_idx = lines
        .iter()
        .position(|l| l.contains("• Core dependencies:"))
        .expect("missing bullet line");
    let cont_line = lines[bullet_idx + 1];
    assert!(
        cont_line.starts_with("    "),
        "expected hanging indent of 4 spaces on bullet continuation, got: {cont_line:?}"
    );

    // Consecutive bullets separated by blank line in markdown should render tightly.
    let second_bullet_idx = lines
        .iter()
        .position(|l| l.contains("• Release profile:"))
        .expect("missing second bullet line");
    assert!(
        !lines[second_bullet_idx - 1].trim().is_empty(),
        "expected tight spacing between consecutive bullets"
    );

    let num_idx = lines
        .iter()
        .position(|l| l.contains("1. First item"))
        .expect("missing numbered list item");
    assert!(
        lines[num_idx + 1].starts_with("     "),
        "expected hanging indent of 5 spaces on numbered list continuation, got: {:?}",
        lines[num_idx + 1]
    );
}

#[test]
fn markdown_inline_italic_nested_bold_code_links_quote_and_table() {
    let mut s = sample_state(false);
    s.config.focus_mode = true;
    s.entries.push(TranscriptEntry::Assistant(
        "**Bold with `code`** and *italic* plus snake_case_name and [docs](https://krautcode.app)\n> quoted note\n| Key | Val |\n| --- | --- |\n| a | 1 |"
            .into(),
    ));
    let backend = TestBackend::new(88, 18);
    let mut term = Terminal::new(backend).unwrap();
    term.draw(|f| render_app(f, &mut s)).unwrap();
    let screen = buffer_to_string(&term);

    assert!(screen.contains("Bold with code"));
    assert!(screen.contains("italic"));
    assert!(screen.contains("snake_case_name"));
    assert!(screen.contains("docs"));
    assert!(screen.contains("│ quoted note"));
    assert!(screen.contains("├─────┼─────┤"));
    assert!(!screen.contains("**Bold"));
    assert!(!screen.contains("*italic*"));
    assert!(!screen.contains("https://krautcode.app"));

    // Confirm snake_case_name is NOT italicized while *italic* IS italicized.
    let buf = term.backend().buffer();
    let mut saw_italic = false;
    let mut snake_italic = false;
    for y in 0..buf.area.height {
        let mut row = String::new();
        for x in 0..buf.area.width {
            if let Some(cell) = buf.cell((x, y)) {
                row.push_str(cell.symbol());
            }
        }
        if let Some(idx) = row.find("italic")
            && let Some(cell) = buf.cell((idx as u16, y))
            && cell.modifier.contains(ratatui::style::Modifier::ITALIC)
        {
            saw_italic = true;
        }
        if let Some(idx) = row.find("snake_case_name")
            && let Some(cell) = buf.cell((idx as u16, y))
            && cell.modifier.contains(ratatui::style::Modifier::ITALIC)
        {
            snake_italic = true;
        }
    }
    assert!(saw_italic, "expected *italic* to carry ITALIC modifier");
    assert!(!snake_italic, "snake_case_name must not be italicized");
}

#[test]
fn ctrl_t_and_click_toggle_tool_expansion() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut s = sample_state(false);
    s.config.focus_mode = false;
    let ten_lines = (1..=10)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    s.entries.push(TranscriptEntry::Tool {
        name: "Read".into(),
        summary: "Cargo.toml".into(),
        output: Some(ten_lines),
        status: ToolRunStatus::Done,
        diff: Vec::new(),
    });

    // Collapsed by default: shows 4 lines + hint.
    let collapsed = render_to_string(&mut s, 80, 20);
    assert!(collapsed.contains("line 4"));
    assert!(!collapsed.contains("line 8"));
    assert!(collapsed.contains("ctrl+t to expand"));
    assert!(
        !s.tool_hitboxes.is_empty(),
        "expected tool hitbox to be recorded"
    );

    // Clicking the recorded tool header row expands that tool.
    let (y_start, _, _) = s.tool_hitboxes[0];
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: y_start,
            modifiers: KeyModifiers::NONE,
        },
    );
    let click_expanded = render_to_string(&mut s, 80, 24);
    assert!(click_expanded.contains("line 10"));
    assert!(click_expanded.contains("ctrl+t to collapse"));

    // Ctrl+T toggles global state and clears per-tool overrides.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
    );
    assert!(s.tools_expanded);
    assert!(s.expanded_tools.is_empty());
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
    );
    assert!(!s.tools_expanded);
    let recollapsed = render_to_string(&mut s, 80, 20);
    assert!(!recollapsed.contains("line 10"));
}

#[test]
fn prompt_box_stays_visible_on_short_terminal() {
    let mut s = sample_state(false);
    s.config.focus_mode = true;
    s.set_input("hello prompt".into());
    s.entries
        .push(TranscriptEntry::Assistant("hello world".into()));

    let single = render_to_string(&mut s, 60, 8);
    assert!(single.contains('❯'), "prompt marker missing at 60x8");
    assert!(
        single.contains("bypass permissions on"),
        "footer mode line missing at 60x8"
    );
    assert!(
        single.contains("────────"),
        "horizontal rules missing at 60x8"
    );

    // Even with >6 lines of input, the clamped prompt box stays pinned above footer.
    s.set_input("a\nb\nc\nd\ne\nf\ng".into());
    let multi = render_to_string(&mut s, 60, 8);
    assert!(
        multi.contains('g'),
        "active bottom prompt line missing at 60x8"
    );
    assert!(
        multi.contains("bypass permissions on"),
        "footer mode line missing on multiline 60x8"
    );
    assert!(
        multi.contains("────────"),
        "horizontal rules missing on multiline 60x8"
    );
}

#[test]
fn exact_scroll_line_count_matches_wrapped_paragraphs() {
    let mut s = sample_state(false);
    s.config.focus_mode = true;
    for i in 0..12 {
        s.entries.push(TranscriptEntry::Assistant(format!(
            "Paragraph {i}: supercalifragilisticexpialidocious word wrapping test with enough words to force multiple lines inside a narrow viewport."
        )));
    }
    s.entries
        .push(TranscriptEntry::Assistant("FINAL_SENTINEL_LINE".into()));

    let screen = render_to_string(&mut s, 44, 16);
    assert!(
        screen.contains("FINAL_SENTINEL_LINE"),
        "auto_scroll clipped the bottom sentinel line:\n{screen}"
    );
    assert_eq!(
        s.scroll,
        s.total_rendered_lines
            .saturating_sub(s.last_viewport_height)
    );
}

#[test]
fn rgb_to_ansi256_rounds_to_nearest_bright_gray_not_floor_gray() {
    use crate::tui_v2::theme::rgb_to_ansi256;
    // Near-white warm fg must NOT floor down to cube index 4 (175 / #afafaf).
    let fg_idx = rgb_to_ansi256(244, 242, 236);
    assert!(
        matches!(fg_idx, 231 | 253..=255),
        "expected bright off-white ANSI256 index, got {fg_idx}"
    );
    // Mid-bright muted text (192, 190, 184) must map near ~188-198 (not 135).
    let muted_idx = rgb_to_ansi256(192, 190, 184);
    assert!(
        muted_idx >= 249 || muted_idx == 188,
        "expected crisp muted ANSI256 index, got {muted_idx}"
    );
}

#[test]
fn text_selection_ctrl_a_replace_word_delete_and_unicode() {
    let mut s = sample_state(false);
    s.set_input("héllo wörld 🚀".into());

    // Ctrl+A selects all chars safely across multibyte UTF-8.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL),
    );
    assert_eq!(s.selection_char_range(), Some((0, 13)));
    assert_eq!(s.cursor_pos, s.input.len());

    // Typing replaces the active selection cleanly.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('X'), KeyModifiers::NONE),
    );
    assert_eq!(s.input, "X");
    assert!(s.selection_char_range().is_none());

    // Paste replaces active selection cleanly.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL),
    );
    handle_paste_event(&mut s, "alpha beta gamma");
    assert_eq!(s.input, "alpha beta gamma");

    // Shift+Left extends selection; Left without Shift collapses to selection start.
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
    assert_eq!(s.selection_char_range(), Some((14, 16)));
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    assert_eq!(s.input_cursor_chars(), 14);
    assert!(s.selection_char_range().is_none());

    // Ctrl+Shift+Left selects word backward; Ctrl+Backspace deletes it.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
    );
    assert_eq!(s.selection_char_range(), Some((11, 14)));
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::CONTROL),
    );
    assert_eq!(s.input, "alpha beta ma");

    // Shift+Home then Delete clears prefix before cursor.
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Home, KeyModifiers::SHIFT));
    assert_eq!(s.selection_char_range(), Some((0, 11)));
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
    assert_eq!(s.input, "ma");

    // Ctrl+Delete deletes word forward.
    s.set_input("one two".into());
    s.move_cursor_home();
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Delete, KeyModifiers::CONTROL),
    );
    assert_eq!(s.input, "two");
}

#[test]
fn mouse_clicks_effort_footer_bg_sandbox_and_outside_dismiss() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut s = sample_state(false);
    s.background_items = vec![BackgroundItem {
        id: "bg-1".into(),
        parent_id: None,
        depth: 0,
        label: "build worker".into(),
        status: "running".into(),
        model: "sonnet".into(),
        effort: EffortLevelView::High,
        elapsed: "1h 12m 16s".into(),
        detail: "pid 42".into(),
        is_frozen: false,
        is_bg_process: true,
    }];
    let screen = render_to_string(&mut s, 100, 24);
    assert!(
        screen.contains("· 1 shell · ↓ to manage"),
        "expected background footer indicator:\n{screen}"
    );

    // Click EffortHint -> opens EffortPicker.
    let effort_hit = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::EffortHint)
        .cloned()
        .expect("missing EffortHint click region");
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: effort_hit.x,
            row: effort_hit.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::EffortPicker { .. })
    ));

    // Render EffortPicker, then click option 0 ("low").
    let _ = render_to_string(&mut s, 100, 24);
    let low_hit = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::ModalOption(0))
        .cloned()
        .expect("missing EffortPicker option 0 region");
    let cmds = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: low_hit.x,
            row: low_hit.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(s.effort, EffortLevelView::Low);
    assert!(s.active_modal.is_none());
    assert_eq!(cmds, vec![TuiCommand::SelectEffort(EffortLevelView::Low)]);

    // Re-render and click FooterBackground -> opens BackgroundModal.
    let _ = render_to_string(&mut s, 100, 24);
    let bg_hit = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::FooterBackground)
        .cloned()
        .expect("missing FooterBackground click region");
    let bg_cmds = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: bg_hit.x,
            row: bg_hit.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::BackgroundModal(_))
    ));
    assert_eq!(bg_cmds, vec![TuiCommand::OpenBackgroundManager]);

    // Render BackgroundModal and click outside -> closes modal cleanly.
    let bg_screen = render_to_string(&mut s, 100, 24);
    assert!(bg_screen.contains("Background Shells & Subagents"));
    assert!(bg_screen.contains("1h 12m 16s"));
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(s.active_modal.is_none());

    // Click FooterSandbox -> opens SandboxModal.
    let _ = render_to_string(&mut s, 100, 24);
    let sb_hit = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::FooterSandbox)
        .cloned()
        .expect("missing FooterSandbox click region");
    let sb_cmds = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sb_hit.x,
            row: sb_hit.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::SandboxModal { .. })
    ));
    assert_eq!(sb_cmds, vec![TuiCommand::OpenSandboxPermissions]);
}

#[test]
fn modal_scroll_lock_sticky_prompt_and_jump_to_bottom_pill() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    let mut s = sample_state(false);
    s.entries
        .push(TranscriptEntry::User("STICKY_PROMPT_HEADER".into()));
    for i in 0..30 {
        s.entries
            .push(TranscriptEntry::Assistant(format!("Reply line {i}")));
    }
    let _ = render_to_string(&mut s, 80, 18);
    let bottom_scroll = s.scroll;
    assert!(bottom_scroll > 0);

    // Sticky top user prompt is shown because latest user prompt scrolled off top.
    let sticky_screen = render_to_string(&mut s, 80, 18);
    assert!(sticky_screen.contains("❯ STICKY_PROMPT_HEADER"));

    // Scroll up: Jump to bottom pill appears and clicking jumps to bottom.
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(!s.auto_scroll);
    let scrolled_val = s.scroll;
    let scrolled_screen = render_to_string(&mut s, 80, 18);
    assert!(scrolled_screen.contains("Jump to bottom (click) ↓"));
    let pill = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::JumpToBottom)
        .cloned()
        .expect("missing JumpToBottom region");
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: pill.x,
            row: pill.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(s.auto_scroll);
    assert_eq!(s.scroll, bottom_scroll);

    // Scrolling while modal is open must NOT move background transcript scroll.
    s.auto_scroll = false;
    s.scroll = scrolled_val;
    s.active_modal = Some(ActiveModal::HelpModal {
        tab: HelpTab::SlashCommands,
        scroll: 0,
    });
    let _ = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert_eq!(s.scroll, scrolled_val);
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::HelpModal { scroll: 3, .. })
    ));
}

#[test]
fn api_error_deduplication_and_one_line_json_cleanup() {
    let mut s = sample_state(false);
    let raw_json = "API error 429 (anthropic):\n{\n  \"type\": \"error\",\n  \"error\": {\n    \"type\": \"rate_limit_error\",\n    \"message\": \"Rate limit exceeded\"\n  }\n}";
    s.apply_event(TuiEvent::OpenModal(ActiveModal::ApiErrorModal {
        kind: ApiErrorKind::RateLimit,
        provider: "anthropic".into(),
        message: raw_json.into(),
        warnings: Vec::new(),
        selected: 2,
        key_input: String::new(),
        entering_key: false,
    }));

    // While modal is open, transcript must NOT contain duplicate error entries.
    assert!(s.entries.is_empty());
    assert!(s.pending_error_for_dismiss.is_some());
    let pending = s.pending_error_for_dismiss.as_deref().unwrap_or("");
    assert!(!pending.contains('\n'), "error summary must be 1 line");

    // Dismissing via Esc pushes AT MOST ONE clean 1-line error entry.
    let _ = handle_key_event(&mut s, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(s.entries.len(), 1);
    assert!(matches!(s.entries[0], TranscriptEntry::Error(_)));
    assert!(s.pending_error_for_dismiss.is_none());
}

#[test]
fn slash_popup_is_full_width_and_clipboard_hint_and_timing_line() {
    let mut s = sample_state(false);
    s.clipboard_has_image = true;
    s.set_input("/".into());
    let screen = render_to_string(&mut s, 96, 24);
    assert!(screen.contains("Image in clipboard · ctrl+v to paste"));
    let top_line = screen
        .lines()
        .find(|l| l.contains('╭') && l.contains("Commands") && l.contains('╮'))
        .expect("missing slash popup border");
    assert_eq!(
        top_line.chars().count(),
        96,
        "expected full-width slash popup"
    );

    // Turn timing line is emitted when busy transitions true -> false.
    s.clear_input();
    s.apply_event(TuiEvent::SetBusy(true));
    s.apply_event(TuiEvent::AppendEntry(TranscriptEntry::Assistant(
        "Done!".into(),
    )));
    s.apply_event(TuiEvent::SetBusy(false));
    let timed = render_to_string(&mut s, 96, 24);
    assert!(
        timed.contains("for ") && timed.contains("· done "),
        "missing timing line:\n{timed}"
    );
    assert!(timed.contains("● Done!"), "missing assistant bullet dot");
}

#[test]
fn exit_confirm_half_popover_and_mouse_hover_highlight() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut s = sample_state(false);
    s.background_items = vec![
        BackgroundItem {
            id: "bg-1".into(),
            parent_id: None,
            depth: 0,
            label: "Wait until azctl is compiled".into(),
            status: "running".into(),
            model: "sonnet".into(),
            effort: EffortLevelView::High,
            elapsed: "12s".into(),
            detail: "pid 123".into(),
            is_frozen: false,
            is_bg_process: true,
        },
        BackgroundItem {
            id: "bg-2".into(),
            parent_id: None,
            depth: 0,
            label: "cd /Users/fschutt/Development/azul-wt".into(),
            status: "running".into(),
            model: "sonnet".into(),
            effort: EffortLevelView::High,
            elapsed: "45s".into(),
            detail: "pid 456".into(),
            is_frozen: false,
            is_bg_process: true,
        },
    ];

    // Quitting with running background tasks opens bottom half-popover instead of quitting immediately.
    let cmds = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
    );
    assert!(cmds.is_empty());
    assert!(!s.should_quit);
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::ExitConfirmModal { selected: 0, .. })
    ));

    let screen = render_to_string(&mut s, 96, 24);
    assert!(screen.contains("Background work is running"));
    assert!(screen.contains("The following will stop when you exit:"));
    assert!(screen.contains("shell · Wait until azctl is compiled"));
    assert!(screen.contains("1. Exit and stop tasks"));
    assert!(screen.contains("2. Move to background and exit"));
    assert!(screen.contains("3. Stay"));
    // Bottom-anchored: last row stays inside the half-popover region.
    let (_, my, mw, mh) = s.modal_rect.expect("missing modal_rect");
    assert_eq!(mw, 96);
    assert_eq!(my + mh, 24);

    // Hovering option 1 moves selection highlight without clicking.
    let opt1 = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::ModalOption(1))
        .cloned()
        .expect("missing ExitConfirmModal option 1 region");
    let (_, changed) = handle_mouse_event_redraw(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Moved,
            column: opt1.x,
            row: opt1.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(changed);
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::ExitConfirmModal { selected: 1, .. })
    ));

    // Clicking Stay (option 2) closes modal and keeps session alive.
    let opt2 = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::ModalOption(2))
        .cloned()
        .expect("missing ExitConfirmModal option 2 region");
    let stay_cmds = handle_mouse_event(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: opt2.x,
            row: opt2.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(stay_cmds.is_empty());
    assert!(s.active_modal.is_none());
    assert!(!s.should_quit);

    // Re-open and choose '1' -> emits QuitStopBackground.
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
    );
    let stop_cmds = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE),
    );
    assert_eq!(stop_cmds, vec![TuiCommand::QuitStopBackground]);
    assert!(s.should_quit);
}

#[test]
fn mouse_hover_highlights_slash_popup_and_effort_picker() {
    use crossterm::event::{MouseEvent, MouseEventKind};
    let mut s = sample_state(false);
    s.set_input("/".into());
    let _ = render_to_string(&mut s, 96, 24);
    let slash2 = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::SlashOption(2))
        .cloned()
        .expect("missing slash option 2 region");
    let (_, changed) = handle_mouse_event_redraw(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Moved,
            column: slash2.x,
            row: slash2.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(changed);
    assert_eq!(s.slash_selected, 2);

    s.clear_input();
    s.active_modal = Some(ActiveModal::EffortPicker { selected: 0 });
    let _ = render_to_string(&mut s, 96, 24);
    let (_, my, mw, mh) = s.modal_rect.expect("missing EffortPicker modal_rect");
    assert_eq!(mw, 96);
    assert_eq!(my + mh, 24);
    let eff3 = s
        .click_regions
        .iter()
        .find(|r| r.target == ClickTarget::ModalOption(3))
        .cloned()
        .expect("missing EffortPicker option 3 region");
    let (_, eff_changed) = handle_mouse_event_redraw(
        &mut s,
        MouseEvent {
            kind: MouseEventKind::Moved,
            column: eff3.x,
            row: eff3.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(eff_changed);
    assert!(matches!(
        s.active_modal,
        Some(ActiveModal::EffortPicker { selected: 3 })
    ));
}

#[test]
fn editor_sync_mirrors_multiline_selection_and_kill_line() {
    let editor_lines = |s: &TuiState| -> Vec<String> { s.editor.lines().to_vec() };
    let mut s = sample_state(false);
    s.set_input("hello\nworld".into());
    assert_eq!(editor_lines(&s), vec!["hello", "world"]);
    assert_eq!(s.editor.cursor(), (1, 5));

    // Ctrl+U kills everything before the cursor and updates TextArea.
    s.move_cursor_left();
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
    );
    assert_eq!(s.input, "d");
    assert_eq!(editor_lines(&s), vec!["d"]);
    assert_eq!(s.editor.cursor(), (0, 0));

    // Ctrl+K kills everything after the cursor and updates TextArea.
    s.set_input("alpha beta".into());
    s.move_cursor_home();
    s.move_cursor_word_right();
    let _ = handle_key_event(
        &mut s,
        KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL),
    );
    assert_eq!(s.input, "alpha ");
    assert_eq!(editor_lines(&s), vec!["alpha "]);

    // Multiline selection mirrors into TextArea and renders cleanly with gutter.
    s.set_input("ab\ncd".into());
    s.select_all_input();
    assert_eq!(s.editor.selection_range(), Some(((0, 0), (1, 2))));
    let screen = render_to_string(&mut s, 60, 12);
    assert!(screen.contains('❯'));
    assert!(screen.contains("ab"));
    assert!(screen.contains("cd"));
}

#[test]
fn image_preview_extracts_unique_pngs_and_renders_strip() {
    use crate::tui_v2::image_preview::{ImagePreviewCache, extract_png_attachments, load_png_file};
    use crate::tui_v2::render::render_app_with_images;
    use std::path::PathBuf;

    let extracted = extract_png_attachments(
        "see @notes.md @/tmp/one.PNG, @/tmp/one.png @/tmp/two.png @/tmp/three.png @/tmp/four.png @/tmp/five.png",
    );
    assert_eq!(
        extracted,
        vec![
            PathBuf::from("/tmp/one.PNG"),
            PathBuf::from("/tmp/one.png"),
            PathBuf::from("/tmp/two.png"),
            PathBuf::from("/tmp/three.png"),
        ]
    );
    let dedup = extract_png_attachments("@/tmp/dup.png @/tmp/dup.png,");
    assert_eq!(dedup, vec![PathBuf::from("/tmp/dup.png")]);

    let dir = std::env::temp_dir().join(format!("kraut_img_preview_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(load_png_file(&dir).is_none());

    let png_path = dir.join("tiny.png");
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([255, 128, 0, 255]),
    ));
    img.save_with_format(&png_path, image::ImageFormat::Png)
        .unwrap();
    assert!(load_png_file(&dir.join("missing.png")).is_none());
    let loaded = load_png_file(&png_path).expect("valid PNG should decode");

    let mut cache = ImagePreviewCache::new();
    cache.insert_decoded(PathBuf::from("/tmp/p1.png"), loaded.clone());
    cache.insert_decoded(PathBuf::from("/tmp/p2.png"), loaded.clone());
    cache.insert_decoded(PathBuf::from("/tmp/p3.png"), loaded.clone());
    cache.insert_decoded(PathBuf::from("/tmp/p4.png"), loaded.clone());
    cache.insert_decoded(png_path.clone(), loaded);
    assert!(!cache.contains(&PathBuf::from("/tmp/p1.png")));
    assert!(cache.contains(&png_path));

    let mut s = sample_state(false);
    s.set_input(format!("@{} describe", png_path.display()));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|f| render_app_with_images(f, &mut s, None))
        .unwrap();
    let without_preview_h = s.last_viewport_height;
    terminal
        .draw(|f| render_app_with_images(f, &mut s, Some(&mut cache)))
        .unwrap();
    let tall = buffer_to_string(&terminal);
    assert!(tall.contains("describe"));
    assert_eq!(s.last_viewport_height + 4, without_preview_h);

    let mut short_term = Terminal::new(TestBackend::new(80, 16)).unwrap();
    short_term
        .draw(|f| render_app_with_images(f, &mut s, None))
        .unwrap();
    let short_without_h = s.last_viewport_height;
    short_term
        .draw(|f| render_app_with_images(f, &mut s, Some(&mut cache)))
        .unwrap();
    assert_eq!(s.last_viewport_height, short_without_h);

    let _ = std::fs::remove_dir_all(&dir);
}
