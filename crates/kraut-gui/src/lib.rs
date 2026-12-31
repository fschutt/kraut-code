#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
    )
)]

use azul::{
    callbacks::{CallbackType, TimerCallbackInfo, TimerCallbackReturn, WriteBackCallbackType},
    component::ComponentEventFilter,
    dom::WebViewEvent,
    gl::U8VecRef,
    iroh::IrohRelayMode,
    option::OptionWebViewEvent,
    prelude::*,
    resources::{ImageRef, RawImage, ResultRawImageDecodeImageError},
    speech::{HeardStatus, Speech},
    task::{
        Duration, OptionThreadSendMsg, SystemTimeDiff, Thread, ThreadId, ThreadReceiveMsg,
        ThreadReceiver, ThreadSendMsg, ThreadSender, ThreadWriteBackMsg, Timer, TimerId,
    },
    widgets::{
        DatePickerState, DateRangePicker, DateRangePickerEvent, DateRangePickerView,
        OptionDateRange, ProgressBar, Sidebar, SidebarEvent, SidebarEventKind, SidebarRow,
        SidebarSection, SplitDirection, SplitPane, Titlebar,
    },
    window::{HwAcceleration, WindowDecorations},
};
use azul_review_link::iroh_link::{IrohLink, IrohOptions};
use azul_review_link::link::Link;
use chrono::{Datelike, Utc};
use kraut_core::{
    CompanionHostEvent, CompanionHostState, DetectedGitHost, DiskOverview, GitBackupProgress,
    GitHost, KRAUT_ALPN, ParsedSessionBlock, ParsedSessionPreview, QrCode, RelaySpec,
    RemoteSessionSummary, SessionSource, UnifiedSession, archive_sessions_to_zip,
    archive_sessions_with_report, azlin_backup_status, backup_sessions_to_git,
    backup_sessions_to_git_with_progress, companion_state_path, compute_disk_overview,
    default_archive_dir, detect_git_hosts, filter_and_sort_oldest_first, format_bytes,
    generate_pairing_offer, parse_iso_date_utc, read_office_as_markdown, read_session_parsed,
    save_pairing_offer, scan_all_sessions,
};

const CALMET_REGULAR: &[u8] = include_bytes!("../../../site/fonts/CalmetUI-Regular.ttf");
const CALMET_ITALIC: &[u8] = include_bytes!("../../../site/fonts/CalmetUI-Italic.ttf");
const CALMET_STACK: &str = "\"Calmet UI\", \"EB Garamond\", \"Hoefler Text\", Georgia, serif";
const MAX_PREVIEW_IMAGES: usize = 8;
const MAX_IMAGE_THUMB_PX: u32 = 960;

const ALLOWED_POPUP_HOSTS: &[&str] = &[
    "ppq.ai",
    "nano-gpt.com",
    "venice.ai",
    "search.brave.com",
    "duckduckgo.com",
];

fn source_color(source: SessionSource) -> &'static str {
    match source {
        SessionSource::ClaudeCode => "#eb8252",
        SessionSource::Antigravity => "#aa8efa",
        SessionSource::GeminiCli => "#60a8fc",
        SessionSource::Codex => "#5ccc92",
        SessionSource::OpenCode => "#2ed4c0",
        SessionSource::Kimi => "#f87180",
    }
}

fn is_allowed_popup_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ALLOWED_POPUP_HOSTS
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

#[derive(Clone)]
enum PendingAction {
    GitBackupAndClean {
        host_idx: usize,
        repo_name: String,
        sessions: Vec<UnifiedSession>,
        total_bytes: u64,
        breakdown: Vec<(String, usize, u64)>,
    },
    ArchiveZipAll {
        dest: std::path::PathBuf,
        sessions: Vec<UnifiedSession>,
        total_bytes: u64,
        breakdown: Vec<(String, usize, u64)>,
    },
}

fn summarize_breakdown(sessions: &[UnifiedSession]) -> Vec<(String, usize, u64)> {
    let mut map: std::collections::BTreeMap<String, (usize, u64)> =
        std::collections::BTreeMap::new();
    for s in sessions {
        let entry = map.entry(s.source.label().to_string()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += s.size_bytes;
    }
    let mut rows: Vec<(String, usize, u64)> = map
        .into_iter()
        .map(|(label, (count, bytes))| (label, count, bytes))
        .collect();
    rows.sort_by(|a, b| b.2.cmp(&a.2));
    rows
}

struct AppState {
    sessions: Vec<UnifiedSession>,
    overview: DiskOverview,
    git_hosts: Vec<DetectedGitHost>,
    filter: Option<SessionSource>,
    selected_idx: Option<usize>,
    preview_parsed: ParsedSessionPreview,
    status_message: String,
    archive_dir: std::path::PathBuf,
    popup_url: Option<String>,
    voice_listening: bool,
    voice_transcript: String,
    iroh_link: Option<IrohLink>,
    companion_host: CompanionHostState,
    relay_spec: RelaySpec,
    poll_timer_active: bool,
    started_at: std::time::Instant,
    pairing_offer_text: Option<String>,
    pairing_qr: Option<QrCode>,
    show_qr_dialog: bool,
    pending_action: Option<PendingAction>,
    show_date_picker: bool,
    date_picker_view: DateRangePickerView,
    date_from: Option<chrono::DateTime<Utc>>,
    date_to: Option<chrono::DateTime<Utc>>,
    date_range_label: Option<String>,
    job_running: bool,
    job_progress_pct: f32,
    job_stage: String,
    job_destination: String,
    job_log: Vec<String>,
    scanning: bool,
    preview_loading: bool,
    preview_request_id: u64,
    active_scan_thread: Option<ThreadId>,
    active_tasks: Vec<(ThreadId, String, std::time::Instant)>,
    monitor_timer_active: bool,
}

impl AppState {
    /// Instant zero-I/O startup state so the window paints in <10 ms while background
    /// Azul `Thread` workers scan local session stores and detect git hosts.
    fn empty() -> Self {
        let archive_dir = default_archive_dir();
        let today = Utc::now().date_naive();
        let date_picker_view = DateRangePickerView::create(today.year() as u32, today.month());
        Self {
            sessions: Vec::new(),
            overview: DiskOverview::default(),
            git_hosts: Vec::new(),
            filter: None,
            selected_idx: None,
            preview_parsed: ParsedSessionPreview {
                blocks: vec![ParsedSessionBlock::Note(
                    "Scanning local session stores off the main thread…".to_string(),
                )],
                ..Default::default()
            },
            status_message: "Scanning local session stores in background…".to_string(),
            archive_dir,
            popup_url: None,
            voice_listening: false,
            voice_transcript: String::new(),
            iroh_link: None,
            companion_host: CompanionHostState::new(Vec::new()),
            relay_spec: RelaySpec::from_env(),
            poll_timer_active: false,
            started_at: std::time::Instant::now(),
            pairing_offer_text: None,
            pairing_qr: None,
            show_qr_dialog: false,
            pending_action: None,
            show_date_picker: false,
            date_picker_view,
            date_from: None,
            date_to: None,
            date_range_label: None,
            job_running: false,
            job_progress_pct: 0.0,
            job_stage: String::new(),
            job_destination: String::new(),
            job_log: Vec::new(),
            scanning: true,
            preview_loading: false,
            preview_request_id: 0,
            active_scan_thread: None,
            active_tasks: Vec::new(),
            monitor_timer_active: false,
        }
    }

    fn apply_scan_result(
        &mut self,
        sessions: Vec<UnifiedSession>,
        git_hosts: Vec<DetectedGitHost>,
    ) {
        self.overview = compute_disk_overview(&sessions);
        self.git_hosts = git_hosts;
        self.sessions = sessions;
        self.scanning = false;
        self.selected_idx = if self.sessions.is_empty() {
            None
        } else {
            Some(0)
        };
        let summaries = self
            .sessions
            .iter()
            .take(64)
            .map(|s| RemoteSessionSummary {
                id: s.id.clone(),
                title: s.title.clone(),
                model: s.source.label().to_string(),
                active: false,
            })
            .collect();
        self.companion_host.set_sessions(summaries);
        let host_note = self
            .git_hosts
            .first()
            .map(|h| {
                format!(
                    " · {} ({})",
                    h.host.label(),
                    h.account.as_deref().unwrap_or("signed in")
                )
            })
            .unwrap_or_default();
        self.status_message = format!(
            "Loaded {} session(s) ({}){host_note}",
            self.overview.total_sessions,
            format_bytes(self.overview.total_bytes)
        );
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let mut idxs: Vec<usize> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| self.filter.is_none_or(|f| s.source == f))
            .filter(|(_, s)| self.date_from.is_none_or(|f| s.modified >= f))
            .filter(|(_, s)| self.date_to.is_none_or(|t| s.modified <= t))
            .map(|(i, _)| i)
            .collect();
        // Always order oldest first so archiving drains oldest sessions before newer ones.
        idxs.sort_by_key(|&i| (self.sessions[i].modified, self.sessions[i].id.as_str()));
        idxs
    }

    fn push_job_log(&mut self, line: String) {
        self.job_log.push(line);
        if self.job_log.len() > 14 {
            let drain = self.job_log.len() - 14;
            self.job_log.drain(..drain);
        }
    }

    fn remove_task(&mut self, id: ThreadId) {
        self.active_tasks.retain(|(tid, _, _)| *tid != id);
        if self.active_scan_thread == Some(id) {
            self.active_scan_thread = None;
        }
    }
}

struct ScanJob {
    thread_id: ThreadId,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct ScanComplete {
    thread_id: ThreadId,
    sessions: Vec<UnifiedSession>,
    git_hosts: Vec<DetectedGitHost>,
}

extern "C" fn scan_sessions_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, on_done)) = init
        .downcast_ref::<ScanJob>()
        .map(|j| (j.thread_id, j.on_done))
    else {
        return;
    };
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let sessions = scan_all_sessions();
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let git_hosts = detect_git_hosts();
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(ScanComplete {
            thread_id,
            sessions,
            git_hosts,
        }),
    )));
}

extern "C" fn on_scan_complete(mut data: RefAny, mut msg: RefAny, info: CallbackInfo) -> Update {
    let Some(res) = msg.downcast_ref::<ScanComplete>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    let first_session = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        d.remove_task(res.thread_id);
        d.apply_scan_result(res.sessions, res.git_hosts);
        d.selected_idx.and_then(|i| d.sessions.get(i).cloned())
    };
    if let Some(session) = first_session {
        return spawn_preview_load(data, info, session);
    }
    Update::RefreshDom
}

struct PreviewJob {
    thread_id: ThreadId,
    request_id: u64,
    session: UnifiedSession,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct PreviewLoaded {
    thread_id: ThreadId,
    request_id: u64,
    preview: ParsedSessionPreview,
}

extern "C" fn preview_session_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, request_id, session, on_done)) = init
        .downcast_ref::<PreviewJob>()
        .map(|j| (j.thread_id, j.request_id, j.session.clone(), j.on_done))
    else {
        return;
    };
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let preview = read_session_parsed(&session, 80, MAX_PREVIEW_IMAGES);
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(PreviewLoaded {
            thread_id,
            request_id,
            preview,
        }),
    )));
}

extern "C" fn on_preview_loaded(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(res) = msg.downcast_ref::<PreviewLoaded>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(res.thread_id);
        // Drop stale slow parses if the user clicked a newer session meanwhile.
        if res.request_id == d.preview_request_id {
            d.preview_loading = false;
            d.preview_parsed = res.preview;
            return Update::RefreshDom;
        }
    }
    Update::DoNothing
}

fn spawn_scan(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let tid = ThreadId::unique();
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if let Some(old_tid) = d.active_scan_thread.take() {
            info.remove_thread(old_tid);
            d.remove_task(old_tid);
        }
        d.scanning = true;
        d.active_scan_thread = Some(tid);
        d.active_tasks.push((
            tid,
            "Scanning sessions & git hosts".to_string(),
            std::time::Instant::now(),
        ));
        d.status_message = "Scanning local session stores in background…".to_string();
    }
    let job = ScanJob {
        thread_id: tid,
        on_done: on_scan_complete,
    };
    info.add_thread(
        tid,
        Thread::create(RefAny::new(job), data, scan_sessions_worker),
    );
    Update::RefreshDom
}

fn spawn_preview_load(mut data: RefAny, mut info: CallbackInfo, session: UnifiedSession) -> Update {
    let tid = ThreadId::unique();
    let req_id = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        d.preview_request_id = d.preview_request_id.wrapping_add(1);
        d.preview_loading = true;
        let short_id: String = session.id.chars().take(12).collect();
        d.active_tasks.push((
            tid,
            format!("Parsing {short_id}"),
            std::time::Instant::now(),
        ));
        d.preview_parsed = ParsedSessionPreview {
            blocks: vec![ParsedSessionBlock::Note(format!(
                "Loading {} ({}) off the main thread…",
                session.title,
                format_bytes(session.size_bytes)
            ))],
            ..Default::default()
        };
        d.preview_request_id
    };
    let job = PreviewJob {
        thread_id: tid,
        request_id: req_id,
        session,
        on_done: on_preview_loaded,
    };
    info.add_thread(
        tid,
        Thread::create(RefAny::new(job), data, preview_session_worker),
    );
    Update::RefreshDom
}

extern "C" fn on_monitor_tick(mut data: RefAny, _info: TimerCallbackInfo) -> TimerCallbackReturn {
    let Some(d) = data.downcast_mut::<AppState>() else {
        return TimerCallbackReturn::terminate_unchanged();
    };
    if d.active_tasks.is_empty() && !d.job_running {
        return TimerCallbackReturn::continue_unchanged();
    }
    TimerCallbackReturn::continue_and_refresh_dom()
}

extern "C" fn on_window_created(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let start_monitor = if let Some(mut d) = data.downcast_mut::<AppState>() {
        if d.monitor_timer_active {
            false
        } else {
            d.monitor_timer_active = true;
            true
        }
    } else {
        false
    };
    if start_monitor {
        let timer = Timer::create(data.clone(), on_monitor_tick, info.get_system_time_fn())
            .with_interval(Duration::System(SystemTimeDiff::from_secs(2)));
        info.add_timer(TimerId::unique(), timer);
    }
    spawn_scan(data, info)
}

extern "C" fn on_cancel_all_tasks(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let tasks: Vec<ThreadId> = d.active_tasks.drain(..).map(|(tid, _, _)| tid).collect();
        for tid in tasks {
            info.remove_thread(tid);
        }
        d.active_scan_thread = None;
        d.scanning = false;
        d.preview_loading = false;
        d.status_message = "Sent terminate signal to background task(s).".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_open_ppq_popup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.popup_url = Some("https://ppq.ai/api-keys".to_string());
        d.status_message = "Opened PayPerQ crypto top-up popup (ephemeral webview).".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_open_venice_popup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.popup_url = Some("https://venice.ai/settings/api".to_string());
        d.status_message = "Opened Venice Web3 API keys popup (ephemeral webview).".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct VoiceListenRequest {
    language: String,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct VoiceHeard {
    text: Option<String>,
    why: String,
}

extern "C" fn voice_listen_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    _receiver: ThreadReceiver,
) {
    let Some((language, on_done)) = init
        .downcast_ref::<VoiceListenRequest>()
        .map(|r| (r.language.clone(), r.on_done))
    else {
        return;
    };
    let heard = Speech::listen_blocking(language.as_str(), 12_000);
    let reply = if matches!(heard.status, HeardStatus::Heard) {
        VoiceHeard {
            text: Some(heard.text.as_str().to_string()),
            why: String::new(),
        }
    } else {
        VoiceHeard {
            text: None,
            why: heard.message.as_str().to_string(),
        }
    };
    let _sent = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(reply),
    )));
}

extern "C" fn on_voice_heard(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(heard) = msg.downcast_ref::<VoiceHeard>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.voice_listening = false;
        match heard.text {
            Some(text) if !text.trim().is_empty() => {
                let cleaned = text.trim().to_string();
                d.voice_transcript = cleaned.clone();
                d.status_message = format!("Voice heard: \"{cleaned}\"");
            }
            Some(_) => {
                d.status_message = "Voice dictation heard silence.".to_string();
            }
            None => {
                let why = if heard.why.trim().is_empty() {
                    "no speech recognized or mic permission denied".to_string()
                } else {
                    heard.why
                };
                d.status_message = format!("Voice dictation stopped: {why}");
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_start_voice_dictation(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if !Speech::is_available() {
        if let Some(mut d) = data.downcast_mut::<AppState>() {
            d.voice_listening = false;
            d.status_message =
                "Voice dictation unavailable on this system (no speech recognizer ready)."
                    .to_string();
            return Update::RefreshDom;
        }
        return Update::DoNothing;
    }
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if d.voice_listening {
            return Update::DoNothing;
        }
        d.voice_listening = true;
        d.status_message = "Listening via Azul Speech (up to 12s)…".to_string();
    }
    let request = VoiceListenRequest {
        language: String::new(),
        on_done: on_voice_heard,
    };
    info.add_thread(
        ThreadId::unique(),
        Thread::create(RefAny::new(request), data, voice_listen_worker),
    );
    Update::RefreshDom
}

extern "C" fn on_close_qr_dialog(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.show_qr_dialog = false;
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_companion_poll_tick(
    mut data: RefAny,
    _info: TimerCallbackInfo,
) -> TimerCallbackReturn {
    let Some(mut d) = data.downcast_mut::<AppState>() else {
        return TimerCallbackReturn::terminate_unchanged();
    };
    let now_ms = u64::try_from(d.started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    let AppState {
        iroh_link,
        companion_host,
        poll_timer_active,
        status_message,
        voice_transcript,
        ..
    } = &mut *d;
    let Some(link) = iroh_link.as_mut() else {
        *poll_timer_active = false;
        return TimerCallbackReturn::terminate_unchanged();
    };
    let events = companion_host.poll(link, now_ms);
    if events.is_empty() {
        return TimerCallbackReturn::continue_unchanged();
    }
    for ev in events {
        match ev {
            CompanionHostEvent::PeerConnected { id, .. } => {
                let short: String = id.chars().take(12).collect();
                *status_message = format!("Phone paired & connected ({short}…).");
            }
            CompanionHostEvent::PeerDisconnected { reason, .. } => {
                *status_message = format!("Phone disconnected: {reason}");
            }
            CompanionHostEvent::PromptSubmitted {
                session_id, prompt, ..
            } => {
                *status_message = format!("Phone prompt [{session_id}]: {prompt}");
            }
            CompanionHostEvent::VoiceText {
                session_id, text, ..
            } => {
                *voice_transcript = text.clone();
                *status_message = format!("Phone voice [{session_id}]: \"{text}\"");
            }
            CompanionHostEvent::PermissionDecision {
                request_id, allow, ..
            } => {
                let verdict = if allow { "allowed" } else { "denied" };
                *status_message = format!("Phone decision [{request_id}]: {verdict}");
            }
            CompanionHostEvent::Interrupted { session_id, .. } => {
                *status_message = format!("Phone interrupted session {session_id}.");
            }
            CompanionHostEvent::ProtocolError { error, .. } => {
                *status_message = format!("Companion frame error: {error}");
            }
            CompanionHostEvent::LinkFailed { text } => {
                *status_message = format!("Companion link error: {text}");
            }
        }
    }
    TimerCallbackReturn::continue_and_refresh_dom()
}

extern "C" fn on_pair_mobile_lan(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let mut start_timer = false;
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if d.iroh_link.is_none() {
            let opts = IrohOptions {
                alpn: KRAUT_ALPN,
                relay: matches!(d.relay_spec, RelaySpec::DefaultN0),
                local_discovery: true,
                ..IrohOptions::default()
            };
            let mut cfg = IrohLink::config(&opts);
            match &d.relay_spec {
                RelaySpec::Disabled => {
                    cfg = cfg.with_relay_mode(IrohRelayMode::Disabled);
                }
                RelaySpec::DefaultN0 => {
                    cfg = cfg.with_relay_mode(IrohRelayMode::Default);
                }
                RelaySpec::Custom(url) => {
                    cfg = cfg
                        .with_relay_mode(IrohRelayMode::Custom)
                        .with_relay_url(url.as_str());
                }
            }
            match IrohLink::bind_config(cfg) {
                Ok(link) => {
                    let ticket = link.ticket();
                    let local_id = link.local_id();
                    match generate_pairing_offer(ticket) {
                        Ok(offer) => {
                            let text = offer.to_text();
                            let qr = QrCode::encode(text.as_bytes()).ok();
                            let _ = save_pairing_offer(&offer, &companion_state_path());
                            let short_id: String = local_id.chars().take(12).collect();
                            d.status_message = format!(
                                "{KRAUT_ALPN} bound ({short_id}…) · relay: {} · saved ({})",
                                d.relay_spec.label(),
                                companion_state_path().display()
                            );
                            d.pairing_qr = qr;
                            d.pairing_offer_text = Some(text);
                            d.show_qr_dialog = true;
                            d.iroh_link = Some(link);
                            if !d.poll_timer_active {
                                d.poll_timer_active = true;
                                start_timer = true;
                            }
                        }
                        Err(e) => {
                            d.status_message = format!("Pairing offer failed: {e}");
                            d.iroh_link = Some(link);
                        }
                    }
                }
                Err(e) => {
                    d.status_message = format!("iRoh bind failed ({}): {e}", d.relay_spec.label());
                }
            }
        } else {
            d.show_qr_dialog = !d.show_qr_dialog;
            if let Some(ref link) = d.iroh_link {
                let short_id: String = link.local_id().chars().take(12).collect();
                d.status_message = format!(
                    "{KRAUT_ALPN} active ({short_id}…) · relay: {}",
                    d.relay_spec.label()
                );
            }
        }
    }
    if start_timer {
        let timer = Timer::create(
            data.clone(),
            on_companion_poll_tick,
            info.get_system_time_fn(),
        )
        .with_interval(Duration::System(SystemTimeDiff::from_millis(250)));
        info.add_timer(TimerId::unique(), timer);
    }
    Update::RefreshDom
}

extern "C" fn on_open_office_doc(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let Some(path_str) = std::env::var("KRAUT_GUI_DOC")
            .ok()
            .filter(|s| !s.trim().is_empty())
        else {
            d.status_message =
                "Set KRAUT_GUI_DOC=/path/to/file.docx (.odt/.xlsx) or run `kraut doc <file>`."
                    .into();
            return Update::RefreshDom;
        };
        let p = std::path::PathBuf::from(path_str.trim());
        match read_office_as_markdown(&p) {
            Ok(md) => {
                d.preview_parsed = ParsedSessionPreview {
                    blocks: vec![ParsedSessionBlock::Turn {
                        role: "document".to_string(),
                        markdown: md,
                    }],
                    ..Default::default()
                };
                d.popup_url = None;
                d.status_message = format!("Opened {} via azlin-office-core.", p.display());
            }
            Err(e) => {
                d.status_message = format!("Failed to open {}: {e}", p.display());
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_check_azlin_drive(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let st = azlin_backup_status();
        d.status_message = if st.has_session {
            format!(
                "Azlin Drive ready (drive={}, refresh_needed={}, endpoint={}, bucket={}) — run `kraut archive --azlin`.",
                st.drive_id.as_deref().unwrap_or("?"),
                st.needs_refresh,
                st.endpoint.as_deref().unwrap_or("unset"),
                st.bucket.as_deref().unwrap_or("unset"),
            )
        } else {
            "Azlin Drive not linked yet — store session JSON in keyring 'azlin-drive-session' or AZLIN_SESSION_JSON.".into()
        };
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_open_search_popup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.popup_url = Some("https://html.duckduckgo.com/html/".to_string());
        d.status_message = "Opened web search popup (ephemeral webview).".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_close_popup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.popup_url = None;
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_popup_nav(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if let OptionWebViewEvent::Some(WebViewEvent::NavigationRequested(nav)) =
        info.get_webview_event()
        && !is_allowed_popup_url(nav.url.as_str())
    {
        info.prevent_default();
        if let Some(mut d) = data.downcast_mut::<AppState>() {
            d.status_message = format!("Blocked off-origin popup navigation: {}", nav.url.as_str());
            return Update::RefreshDom;
        }
    }
    Update::DoNothing
}

extern "C" fn on_refresh(data: RefAny, info: CallbackInfo) -> Update {
    spawn_scan(data, info)
}

extern "C" fn on_archive_selected(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let Some(idx) = d.selected_idx else {
            d.status_message = "No session selected.".to_string();
            return Update::RefreshDom;
        };
        let Some(session) = d.sessions.get(idx).cloned() else {
            return Update::DoNothing;
        };
        let short_id: String = session.id.chars().take(12).collect();
        let file_name = format!(
            "{}-{}-{}.zip",
            session.source.slug(),
            short_id,
            Utc::now().format("%Y%m%d-%H%M%S")
        );
        let dest = d.archive_dir.join(file_name);
        match archive_sessions_to_zip(&[session.clone()], &dest) {
            Ok((path, zip_bytes)) => {
                d.status_message = format!(
                    "Archived {} -> {} ({})",
                    format_bytes(session.size_bytes),
                    path.display(),
                    format_bytes(zip_bytes)
                );
            }
            Err(e) => {
                d.status_message = format!("Archive error: {e}");
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_backup_git_cleanup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let Some(host) = d.git_hosts.first().map(|h| h.host) else {
            d.status_message = "No authenticated `gh` or `glab` CLI detected.".to_string();
            return Update::RefreshDom;
        };
        let idxs = d.filtered_indices();
        let chosen: Vec<UnifiedSession> = idxs
            .into_iter()
            .filter_map(|i| d.sessions.get(i).cloned())
            .collect();
        if chosen.is_empty() {
            d.status_message = "No sessions in current filter to back up.".to_string();
            return Update::RefreshDom;
        }
        let repo_name = "kraut-session-archive".to_string();
        // Always run a dry-run preview first — never push or delete immediately on click.
        match backup_sessions_to_git(host, &repo_name, &chosen, true, true) {
            Ok(dry) => {
                let breakdown = summarize_breakdown(&chosen);
                d.status_message = format!(
                    "DRY RUN: {} session(s) ({}) ready for private '{}' — review and confirm (nothing deleted yet).",
                    dry.sessions_pushed,
                    format_bytes(dry.bytes_freed),
                    dry.repo
                );
                d.pending_action = Some(PendingAction::GitBackupAndClean {
                    host_idx: 0,
                    repo_name,
                    sessions: chosen,
                    total_bytes: dry.bytes_freed,
                    breakdown,
                });
            }
            Err(e) => {
                d.status_message = format!("Dry-run failed (nothing changed): {e}");
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_archive_all(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let idxs = d.filtered_indices();
        let chosen: Vec<UnifiedSession> = idxs
            .into_iter()
            .filter_map(|i| d.sessions.get(i).cloned())
            .collect();
        if chosen.is_empty() {
            d.status_message = "No sessions in current filter to archive.".to_string();
            return Update::RefreshDom;
        }
        let total_bytes: u64 = chosen.iter().map(|s| s.size_bytes).sum();
        let tag = d
            .filter
            .map(|f| f.slug().to_string())
            .unwrap_or_else(|| "all".to_string());
        let dest = d.archive_dir.join(format!(
            "kraut-backup-{tag}-{}.zip",
            Utc::now().format("%Y%m%d-%H%M%S")
        ));
        let breakdown = summarize_breakdown(&chosen);
        d.status_message = format!(
            "DRY RUN: {} session(s) ({}) will be written to {} — confirm or cancel.",
            chosen.len(),
            format_bytes(total_bytes),
            dest.display()
        );
        d.pending_action = Some(PendingAction::ArchiveZipAll {
            dest,
            sessions: chosen,
            total_bytes,
            breakdown,
        });
        return Update::RefreshDom;
    }
    Update::DoNothing
}

fn picker_state_to_iso(d: DatePickerState) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

extern "C" fn on_toggle_date_picker(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.show_date_picker = !d.show_date_picker;
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_clear_dates(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let today = Utc::now().date_naive();
        d.date_from = None;
        d.date_to = None;
        d.date_range_label = None;
        d.date_picker_view = DateRangePickerView::create(today.year() as u32, today.month());
        d.status_message = "Cleared date range filter (showing oldest first).".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_date_range_event(
    mut data: RefAny,
    _: CallbackInfo,
    ev: DateRangePickerEvent,
) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.date_picker_view = ev.view;
        if let OptionDateRange::Some(r) = ev.view.range {
            let from_s = picker_state_to_iso(r.start);
            let to_s = picker_state_to_iso(r.end);
            d.date_from = parse_iso_date_utc(&from_s, false);
            d.date_to = parse_iso_date_utc(&to_s, true);
            d.date_range_label = Some(format!("{from_s} → {to_s}"));
            let count = d.filtered_indices().len();
            d.status_message =
                format!("Date filter: {from_s} → {to_s} ({count} session(s), oldest first)");
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct GitBackupJob {
    host: GitHost,
    repo_name: String,
    sessions: Vec<UnifiedSession>,
    delete_local: bool,
    on_progress: WriteBackCallbackType,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct GitJobFinished {
    delete_local: bool,
    result: Result<kraut_core::GitBackupReport, String>,
}

extern "C" fn git_backup_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    _receiver: ThreadReceiver,
) {
    let Some((host, repo_name, sessions, delete_local, on_progress, on_done)) =
        init.downcast_ref::<GitBackupJob>().map(|j| {
            (
                j.host,
                j.repo_name.clone(),
                j.sessions.clone(),
                j.delete_local,
                j.on_progress,
                j.on_done,
            )
        })
    else {
        return;
    };
    let res = backup_sessions_to_git_with_progress(
        host,
        &repo_name,
        &sessions,
        delete_local,
        false,
        |ev: GitBackupProgress| {
            let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
                on_progress,
                RefAny::new(ev),
            )));
        },
    )
    .map_err(|e| e.to_string());
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(GitJobFinished {
            delete_local,
            result: res,
        }),
    )));
}

extern "C" fn on_backup_progress(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(ev) = msg.downcast_ref::<GitBackupProgress>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.job_running = ev.stage != "done" || ev.current < ev.total;
        d.job_progress_pct = ev.percent;
        d.job_stage = ev.stage.to_ascii_uppercase();
        d.job_destination = ev.destination.clone();
        d.status_message = ev.message.clone();
        d.push_job_log(ev.message);
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_git_job_done(mut data: RefAny, mut msg: RefAny, info: CallbackInfo) -> Update {
    let Some(fin) = msg.downcast_ref::<GitJobFinished>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    let should_rescan = if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.job_running = false;
        d.job_progress_pct = 100.0;
        match fin.result {
            Ok(rep) => {
                d.job_stage = "DONE".to_string();
                let suffix = if fin.delete_local {
                    format!("{} deleted/freed", format_bytes(rep.bytes_freed))
                } else {
                    "local copies kept".to_string()
                };
                let summary = format!(
                    "Done: {} pushed to '{}' · {suffix} · {} unique / {} dedup images · {} failed",
                    rep.sessions_pushed,
                    rep.repo,
                    rep.unique_images_extracted,
                    rep.duplicate_images_deduped,
                    rep.failed_sessions.len()
                );
                d.status_message = summary.clone();
                d.push_job_log(summary);
                fin.delete_local
            }
            Err(e) => {
                d.job_stage = "ERROR".to_string();
                let msg = format!("Git backup error (nothing deleted): {e}");
                d.status_message = msg.clone();
                d.push_job_log(msg);
                false
            }
        }
    } else {
        false
    };
    if should_rescan {
        return spawn_scan(data, info);
    }
    Update::RefreshDom
}

struct ZipBackupJob {
    dest: std::path::PathBuf,
    sessions: Vec<UnifiedSession>,
    total_bytes: u64,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct ZipJobFinished {
    total_bytes: u64,
    result: Result<kraut_core::ArchiveReport, String>,
}

extern "C" fn zip_backup_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    _receiver: ThreadReceiver,
) {
    let Some((dest, sessions, total_bytes, on_done)) = init
        .downcast_ref::<ZipBackupJob>()
        .map(|j| (j.dest.clone(), j.sessions.clone(), j.total_bytes, j.on_done))
    else {
        return;
    };
    let ordered = filter_and_sort_oldest_first(&sessions, None, None);
    let res = archive_sessions_with_report(&ordered, &dest, true).map_err(|e| e.to_string());
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(ZipJobFinished {
            total_bytes,
            result: res,
        }),
    )));
}

extern "C" fn on_zip_job_done(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(fin) = msg.downcast_ref::<ZipJobFinished>().map(Clone::clone) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.job_running = false;
        d.job_progress_pct = 100.0;
        match fin.result {
            Ok(rep) => {
                d.job_stage = "DONE".to_string();
                let msg = format!(
                    "Archived {} session(s) ({} -> {}) to {} (local copies kept)",
                    rep.sessions_archived,
                    format_bytes(fin.total_bytes),
                    format_bytes(rep.zip_bytes),
                    rep.zip_path.display()
                );
                d.status_message = msg.clone();
                d.push_job_log(msg);
            }
            Err(e) => {
                d.job_stage = "ERROR".to_string();
                let msg = format!("Zip backup error (local copies kept): {e}");
                d.status_message = msg.clone();
                d.push_job_log(msg);
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

fn spawn_pending_git(mut data: RefAny, mut info: CallbackInfo, delete_local: bool) -> Update {
    let job_spec = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        if d.job_running {
            d.status_message = "Another archive job is already running.".to_string();
            return Update::RefreshDom;
        }
        let Some(PendingAction::GitBackupAndClean {
            host_idx,
            repo_name,
            sessions,
            ..
        }) = d.pending_action.take()
        else {
            return Update::DoNothing;
        };
        let Some(host) = d.git_hosts.get(host_idx).map(|h| h.host) else {
            d.status_message = "Git host no longer available (nothing deleted).".to_string();
            return Update::RefreshDom;
        };
        let ordered = filter_and_sort_oldest_first(&sessions, None, None);
        d.job_running = true;
        d.job_progress_pct = 0.0;
        d.job_stage = "PREPARING".to_string();
        d.job_destination = format!("private repo '{repo_name}'");
        d.job_log.clear();
        let mode = if delete_local {
            "push + verify + DELETE local"
        } else {
            "push + verify (keep local)"
        };
        let start_msg = format!(
            "Starting {} session(s) oldest-first -> '{repo_name}' ({mode})",
            ordered.len()
        );
        d.status_message = start_msg.clone();
        d.push_job_log(start_msg);
        (host, repo_name, ordered)
    };
    let (host, repo_name, sessions) = job_spec;
    let job = GitBackupJob {
        host,
        repo_name,
        sessions,
        delete_local,
        on_progress: on_backup_progress,
        on_done: on_git_job_done,
    };
    info.add_thread(
        ThreadId::unique(),
        Thread::create(RefAny::new(job), data, git_backup_worker),
    );
    Update::RefreshDom
}

extern "C" fn on_confirm_pending(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let kind = data
        .downcast_ref::<AppState>()
        .and_then(|d| d.pending_action.clone());
    match kind {
        Some(PendingAction::GitBackupAndClean { .. }) => spawn_pending_git(data, info, true),
        Some(PendingAction::ArchiveZipAll {
            dest,
            sessions,
            total_bytes,
            ..
        }) => {
            if let Some(mut d) = data.downcast_mut::<AppState>() {
                if d.job_running {
                    d.status_message = "Another archive job is already running.".to_string();
                    return Update::RefreshDom;
                }
                d.pending_action = None;
                d.job_running = true;
                d.job_progress_pct = 20.0;
                d.job_stage = "ZIPPING".to_string();
                d.job_destination = dest.display().to_string();
                d.job_log.clear();
                let msg = format!(
                    "Archiving {} session(s) ({}) oldest-first -> {} (local copies kept)",
                    sessions.len(),
                    format_bytes(total_bytes),
                    dest.display()
                );
                d.status_message = msg.clone();
                d.push_job_log(msg);
            }
            let job = ZipBackupJob {
                dest,
                sessions,
                total_bytes,
                on_done: on_zip_job_done,
            };
            info.add_thread(
                ThreadId::unique(),
                Thread::create(RefAny::new(job), data, zip_backup_worker),
            );
            Update::RefreshDom
        }
        None => Update::DoNothing,
    }
}

extern "C" fn on_confirm_git_keep_local(data: RefAny, info: CallbackInfo) -> Update {
    spawn_pending_git(data, info, false)
}

extern "C" fn on_cancel_pending(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.pending_action = None;
        d.status_message = "Cancelled — no sessions were pushed, zipped, or deleted.".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

fn action_btn(label: &str, bg: &str, fg: &str, data: RefAny, cb: CallbackType) -> Dom {
    let mut b = Dom::create_div();
    b.set_css(
        format!(
            "background-color: {bg}; color: {fg}; padding: 6px 10px; border-radius: 6px; \
             font-size: 12px; font-weight: bold; margin-right: 6px; margin-bottom: 6px; \
             cursor: pointer;"
        )
        .as_str(),
    );
    b.add_child(Dom::create_p_with_text(label));
    b.add_callback(EventFilter::Hover(HoverEventFilter::MouseUp), data, cb);
    b
}

const TAG_FILTER_ALL: usize = 1;
const TAG_FILTER_CLAUDE: usize = 2;
const TAG_FILTER_AGY: usize = 3;
const TAG_FILTER_GEMINI: usize = 4;
const TAG_FILTER_CODEX: usize = 5;
const TAG_FILTER_OPENCODE: usize = 6;
const TAG_FILTER_KIMI: usize = 7;

const TAG_DATE_RANGE: usize = 10;
const TAG_CLEAR_DATES: usize = 11;
const TAG_ARCHIVE_SELECTED: usize = 12;
const TAG_BACKUP_VISIBLE: usize = 13;
const TAG_GIT_BACKUP: usize = 14;
const TAG_AZLIN_DRIVE: usize = 15;
const TAG_OPEN_DOC: usize = 16;
const TAG_PAIR_LAN: usize = 17;
const TAG_VOICE: usize = 18;
const TAG_WEB_SEARCH: usize = 19;
const TAG_PPQ: usize = 20;
const TAG_VENICE: usize = 21;
const TAG_REFRESH: usize = 22;

extern "C" fn on_sidebar_event(data: RefAny, info: CallbackInfo, ev: SidebarEvent) -> Update {
    if ev.kind != SidebarEventKind::RowClicked {
        return Update::DoNothing;
    }
    match ev.tag {
        TAG_FILTER_ALL => {
            let mut d_ref = data;
            if let Some(mut d) = d_ref.downcast_mut::<AppState>() {
                d.filter = None;
            }
            Update::RefreshDom
        }
        TAG_FILTER_CLAUDE => set_source_filter(data, Some(SessionSource::ClaudeCode)),
        TAG_FILTER_AGY => set_source_filter(data, Some(SessionSource::Antigravity)),
        TAG_FILTER_GEMINI => set_source_filter(data, Some(SessionSource::GeminiCli)),
        TAG_FILTER_CODEX => set_source_filter(data, Some(SessionSource::Codex)),
        TAG_FILTER_OPENCODE => set_source_filter(data, Some(SessionSource::OpenCode)),
        TAG_FILTER_KIMI => set_source_filter(data, Some(SessionSource::Kimi)),
        TAG_DATE_RANGE => on_toggle_date_picker(data, info),
        TAG_CLEAR_DATES => on_clear_dates(data, info),
        TAG_ARCHIVE_SELECTED => on_archive_selected(data, info),
        TAG_BACKUP_VISIBLE => on_archive_all(data, info),
        TAG_GIT_BACKUP => on_backup_git_cleanup(data, info),
        TAG_AZLIN_DRIVE => on_check_azlin_drive(data, info),
        TAG_OPEN_DOC => on_open_office_doc(data, info),
        TAG_PAIR_LAN => on_pair_mobile_lan(data, info),
        TAG_VOICE => on_start_voice_dictation(data, info),
        TAG_WEB_SEARCH => on_open_search_popup(data, info),
        TAG_PPQ => on_open_ppq_popup(data, info),
        TAG_VENICE => on_open_venice_popup(data, info),
        TAG_REFRESH => on_refresh(data, info),
        _ => Update::DoNothing,
    }
}

fn set_source_filter(mut data: RefAny, src: Option<SessionSource>) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.filter = src;
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct RowSelection {
    app: RefAny,
    idx: usize,
}

extern "C" fn on_click_session(mut data: RefAny, info: CallbackInfo) -> Update {
    let target = {
        let Some(sel) = data.downcast_ref::<RowSelection>() else {
            return Update::DoNothing;
        };
        (sel.app.clone(), sel.idx)
    };
    let (mut app_ref, idx) = target;
    let session = if let Some(mut d) = app_ref.downcast_mut::<AppState>() {
        d.selected_idx = Some(idx);
        d.sessions.get(idx).cloned()
    } else {
        None
    };
    if let Some(s) = session {
        return spawn_preview_load(app_ref, info, s);
    }
    Update::RefreshDom
}

extern "C" fn layout(mut data: RefAny, _: LayoutCallbackInfo) -> Dom {
    let data_handle = data.clone();
    let Some(state) = data.downcast_ref::<AppState>() else {
        return Dom::create_body();
    };

    // ---- 1. Left Navigation Sidebar (reusing Azul's native Sidebar kit widget) ----
    let count_for = |src: Option<SessionSource>| -> String {
        let bytes: u64 = state
            .sessions
            .iter()
            .filter(|s| src.is_none_or(|f| s.source == f))
            .map(|s| s.size_bytes)
            .sum();
        format_bytes(bytes)
    };
    let mut sources_section = SidebarSection::create(azul::str::String::from("Sources"))
        .with_row(
            SidebarRow::create(azul::str::String::from("All Sessions"))
                .with_badge(azul::str::String::from(count_for(None)))
                .with_selected(state.filter.is_none())
                .with_tag(TAG_FILTER_ALL),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Claude / Kraut"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::ClaudeCode,
                ))))
                .with_selected(state.filter == Some(SessionSource::ClaudeCode))
                .with_tag(TAG_FILTER_CLAUDE),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Antigravity"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::Antigravity,
                ))))
                .with_selected(state.filter == Some(SessionSource::Antigravity))
                .with_tag(TAG_FILTER_AGY),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Gemini CLI"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::GeminiCli,
                ))))
                .with_selected(state.filter == Some(SessionSource::GeminiCli))
                .with_tag(TAG_FILTER_GEMINI),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Codex"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::Codex,
                ))))
                .with_selected(state.filter == Some(SessionSource::Codex))
                .with_tag(TAG_FILTER_CODEX),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("OpenCode"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::OpenCode,
                ))))
                .with_selected(state.filter == Some(SessionSource::OpenCode))
                .with_tag(TAG_FILTER_OPENCODE),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Kimi"))
                .with_badge(azul::str::String::from(count_for(Some(
                    SessionSource::Kimi,
                ))))
                .with_selected(state.filter == Some(SessionSource::Kimi))
                .with_tag(TAG_FILTER_KIMI),
        );
    let _ = &mut sources_section;

    let mut actions_section = SidebarSection::create(azul::str::String::from("Archive & Tools"))
        .with_row(
            SidebarRow::create(azul::str::String::from(if state.show_date_picker {
                "Hide Date Range"
            } else {
                "Date Range Filter"
            }))
            .with_tag(TAG_DATE_RANGE),
        );
    if state.date_range_label.is_some() {
        actions_section.add_row(
            SidebarRow::create(azul::str::String::from("Clear Date Filter"))
                .with_tag(TAG_CLEAR_DATES),
        );
    }
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Archive Selected (.zip)"))
            .with_tag(TAG_ARCHIVE_SELECTED),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Backup Visible (.zip)"))
            .with_tag(TAG_BACKUP_VISIBLE),
    );
    if let Some(h) = state.git_hosts.first() {
        actions_section.add_row(
            SidebarRow::create(azul::str::String::from(format!(
                "Private {} Dry Run",
                h.host.cli_name()
            )))
            .with_tag(TAG_GIT_BACKUP),
        );
    }
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Azlin Drive")).with_tag(TAG_AZLIN_DRIVE),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Open Office Doc")).with_tag(TAG_OPEN_DOC),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from(if state.iroh_link.is_some() {
            "LAN Pairing Active"
        } else {
            "Pair Mobile (LAN)"
        }))
        .with_tag(TAG_PAIR_LAN),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from(if state.voice_listening {
            "Listening…"
        } else {
            "Dictate (Voice)"
        }))
        .with_tag(TAG_VOICE),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Web Search")).with_tag(TAG_WEB_SEARCH),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Crypto Top-Up (PPQ)")).with_tag(TAG_PPQ),
    );
    actions_section.add_row(
        SidebarRow::create(azul::str::String::from("Venice Web3 Keys")).with_tag(TAG_VENICE),
    );
    actions_section
        .add_row(SidebarRow::create(azul::str::String::from("Refresh")).with_tag(TAG_REFRESH));

    let nav_sidebar = Sidebar::create()
        .with_section(sources_section)
        .with_section(actions_section)
        .with_on_event(data_handle.clone(), on_sidebar_event)
        .dom();

    // ---- 2. Secondary Sidebar Column (Scrollable Oldest-First Session List) ----
    let mut session_list_pane = Dom::create_div();
    session_list_pane.set_css(
        "min-width: 240px; height: 100%; background-color: #111813; \
         color: #e8f1e9; display: flex; flex-direction: column;",
    );
    let mut list_hdr = Dom::create_div();
    list_hdr.set_css("padding: 10px 12px; border-bottom: 1px solid #263529;");
    let mut lh_title = Dom::create_p_with_text(
        format!(
            "Sessions ({}) · oldest first",
            state.filtered_indices().len()
        )
        .as_str(),
    );
    lh_title.set_css("font-size: 12px; font-weight: bold; color: #8de08b; margin: 0 0 2px 0;");
    list_hdr.add_child(lh_title);
    let mut lh_sub = Dom::create_p_with_text(
        format!(
            "Total disk: {}  ·  {}",
            format_bytes(state.overview.total_bytes),
            state.date_range_label.as_deref().unwrap_or("all dates")
        )
        .as_str(),
    );
    lh_sub.set_css("font-size: 10px; color: #9db49f; margin: 0;");
    list_hdr.add_child(lh_sub);
    session_list_pane.add_child(list_hdr);

    // Scrollable session list
    let mut list = Dom::create_div();
    list.set_css("flex-grow: 1; overflow-y: auto; display: flex; flex-direction: column;");
    let filtered = state.filtered_indices();
    for idx in filtered {
        let s = &state.sessions[idx];
        let is_selected = state.selected_idx == Some(idx);
        let bg = if is_selected { "#203324" } else { "#111813" };
        let scolor = source_color(s.source);
        let mut row = Dom::create_div();
        row.set_css(
            format!(
                "padding: 10px 12px; background-color: {bg}; \
                 border-left: 3px solid {scolor}; \
                 border-bottom: 1px solid #1b261e; cursor: pointer;"
            )
            .as_str(),
        );
        let mut top = Dom::create_p_with_text(
            format!("● {} · {}", s.source.label(), format_bytes(s.size_bytes)).as_str(),
        );
        top.set_css(
            format!("font-size: 11px; color: {scolor}; font-weight: bold; margin: 0 0 2px 0;")
                .as_str(),
        );
        row.add_child(top);

        let mut name = Dom::create_p_with_text(s.title.as_str());
        name.set_css("font-size: 12px; color: #e8f1e9; margin: 0 0 2px 0;");
        row.add_child(name);

        let mut meta = Dom::create_p_with_text(
            format!(
                "{} file(s) · {}",
                s.file_count,
                s.modified.format("%Y-%m-%d %H:%M")
            )
            .as_str(),
        );
        meta.set_css("font-size: 10px; color: #7e9682; margin: 0;");
        row.add_child(meta);

        row.add_callback(
            EventFilter::Hover(HoverEventFilter::MouseUp),
            RefAny::new(RowSelection {
                app: data_handle.clone(),
                idx,
            }),
            on_click_session,
        );
        list.add_child(row);
    }
    session_list_pane.add_child(list);

    // ---- Main Pane (Disk Breakdown + Archive Status + Conversation Preview) ----
    let mut main_pane = Dom::create_div();
    main_pane.set_css(
        "flex-grow: 1; height: 100%; background-color: #0d120e; color: #e3eee4; \
         display: flex; flex-direction: column;",
    );

    // Disk Overview bar (replaces account section)
    let mut overview_bar = Dom::create_div();
    overview_bar.set_css(
        "padding: 12px 16px; background-color: #151e17; border-bottom: 1px solid #263529;",
    );
    let mut ov_title = Dom::create_p_with_text("Storage Overview (Local Conversations)");
    ov_title.set_css("font-size: 12px; font-weight: bold; color: #8de08b; margin: 0 0 4px 0;");
    overview_bar.add_child(ov_title);

    let mut summary_parts: Vec<String> = state
        .overview
        .by_source
        .iter()
        .map(|(src, (count, bytes))| format!("{src}: {} ({count})", format_bytes(*bytes)))
        .collect();
    if summary_parts.is_empty() {
        summary_parts.push("No local session stores found.".to_string());
    }
    let mut ov_text = Dom::create_p_with_text(summary_parts.join("   ·   ").as_str());
    ov_text.set_css("font-size: 11px; color: #b5cbb7; margin: 0 0 4px 0;");
    overview_bar.add_child(ov_text);

    let mut status = Dom::create_p_with_text(state.status_message.as_str());
    status.set_css("font-size: 11px; color: #87b585; margin: 0;");
    overview_bar.add_child(status);
    if !state.voice_transcript.is_empty() {
        let mut vt =
            Dom::create_p_with_text(format!("🎙 Dictated: {}", state.voice_transcript).as_str());
        vt.set_css("font-size: 11px; color: #f0d39e; margin: 4px 0 0 0;");
        overview_bar.add_child(vt);
    }
    if let Some(ref offer) = state.pairing_offer_text {
        let preview: String = offer.chars().take(72).collect();
        let mut po = Dom::create_p_with_text(format!("📡 LAN Offer (azrv2): {preview}…").as_str());
        po.set_css("font-size: 11px; color: #9ad1ff; margin: 4px 0 0 0; font-family: monospace;");
        overview_bar.add_child(po);
    }
    if !state.active_tasks.is_empty() {
        let mut task_bar = Dom::create_div();
        task_bar.set_css(
            "display: flex; flex-direction: row; justify-content: space-between; \
             align-items: center; padding: 6px 12px; margin: 8px 16px 0 16px; \
             background-color: #16201a; border: 1px solid #2e4735; border-radius: 6px;",
        );
        let labels: Vec<String> = state
            .active_tasks
            .iter()
            .map(|(_, lbl, started)| format!("{lbl} ({:.1}s)", started.elapsed().as_secs_f32()))
            .collect();
        let mut ttxt =
            Dom::create_p_with_text(format!("Background: {}", labels.join("  ·  ")).as_str());
        ttxt.set_css("font-size: 11px; color: #a7d6ab; margin: 0;");
        task_bar.add_child(ttxt);
        task_bar.add_child(action_btn(
            "Cancel",
            "#4f2424",
            "#ffd6d6",
            data_handle.clone(),
            on_cancel_all_tasks,
        ));
        main_pane.add_child(task_bar);
    }

    main_pane.add_child(overview_bar);

    // Azul DateRangePicker widget (filters sessions by date, always ordered oldest first)
    if state.show_date_picker {
        let mut dp_card = Dom::create_div();
        dp_card.set_css(
            "display: flex; flex-direction: column; gap: 6px; padding: 12px 16px; \
             margin: 12px 16px 0 16px; background-color: #141f17; \
             border: 1px solid #35543c; border-radius: 8px;",
        );
        let mut dp_title = Dom::create_p_with_text(
            format!(
                "Archive Date Range (oldest first)  ·  {}",
                state.date_range_label.as_deref().unwrap_or("all dates")
            )
            .as_str(),
        );
        dp_title.set_css("font-size: 12px; font-weight: bold; color: #8de08b; margin: 0;");
        dp_card.add_child(dp_title);
        let today_naive = Utc::now().date_naive();
        let today_state = DatePickerState {
            year: today_naive.year() as u32,
            month: today_naive.month(),
            day: today_naive.day(),
        };
        dp_card.add_child(
            DateRangePicker::create(state.date_picker_view, today_state)
                .with_on_event(data_handle.clone(), on_date_range_event)
                .dom(),
        );
        main_pane.add_child(dp_card);
    }

    // Live backup/cleanup progress card (reuses Azul's native ProgressBar widget)
    if state.job_running || !state.job_log.is_empty() {
        let mut job_card = Dom::create_div();
        job_card.set_css(
            "display: flex; flex-direction: column; gap: 6px; padding: 12px 16px; \
             margin: 12px 16px 0 16px; background-color: #121c16; \
             border: 1px solid #396144; border-radius: 8px;",
        );
        let mut job_hdr = Dom::create_p_with_text(
            format!(
                "{}  ·  {:.0}%  ·  {}",
                if state.job_stage.is_empty() {
                    "RUNNING"
                } else {
                    state.job_stage.as_str()
                },
                state.job_progress_pct,
                state.job_destination
            )
            .as_str(),
        );
        job_hdr.set_css("font-size: 12px; font-weight: bold; color: #9de8a0; margin: 0;");
        job_card.add_child(job_hdr);
        job_card.add_child(ProgressBar::create(state.job_progress_pct).dom());
        for line in state.job_log.iter().rev().take(8).rev() {
            let color = if line.contains("Deleting local") {
                "#ff9e9e"
            } else if line.contains("FAILED") || line.contains("error") {
                "#ffb38a"
            } else {
                "#cde3cf"
            };
            let mut log_row = Dom::create_p_with_text(line.as_str());
            log_row.set_css(
                format!(
                    "font-family: monospace; font-size: 11px; line-height: 1.35; \
                     color: {color}; margin: 0;"
                )
                .as_str(),
            );
            job_card.add_child(log_row);
        }
        main_pane.add_child(job_card);
    }

    // Dry-run confirmation banner (never deletes or writes batch backups without explicit approval)
    if let Some(ref pending) = state.pending_action {
        let mut card = Dom::create_div();
        card.set_css(
            "display: flex; flex-direction: column; gap: 6px; padding: 14px 16px; \
             margin: 12px 16px 0 16px; background-color: #241914; \
             border: 1px solid #d97a4a; border-radius: 8px;",
        );
        let (heading, target_line, sessions_ref, total_bytes, breakdown, is_git) = match pending {
            PendingAction::GitBackupAndClean {
                repo_name,
                sessions,
                total_bytes,
                breakdown,
                ..
            } => (
                "DRY RUN — Review Private Repo Backup & Local Cleanup",
                format!(
                    "Target: private repo '{repo_name}'  ·  {} session(s)  ·  {}",
                    sessions.len(),
                    format_bytes(*total_bytes)
                ),
                sessions.as_slice(),
                *total_bytes,
                breakdown.as_slice(),
                true,
            ),
            PendingAction::ArchiveZipAll {
                dest,
                sessions,
                total_bytes,
                breakdown,
            } => (
                "DRY RUN — Review Zip Backup Plan",
                format!(
                    "Target: {}  ·  {} session(s)  ·  {}",
                    dest.display(),
                    sessions.len(),
                    format_bytes(*total_bytes)
                ),
                sessions.as_slice(),
                *total_bytes,
                breakdown.as_slice(),
                false,
            ),
        };
        let mut h = Dom::create_p_with_text(heading);
        h.set_css("font-size: 13px; font-weight: bold; color: #ffb38a; margin: 0;");
        card.add_child(h);

        let mut tgt = Dom::create_p_with_text(
            format!(
                "{target_line}  ·  Order: oldest first  ·  Range: {}",
                state.date_range_label.as_deref().unwrap_or("all dates")
            )
            .as_str(),
        );
        tgt.set_css("font-size: 11px; color: #f4e6dc; margin: 0; font-family: monospace;");
        card.add_child(tgt);

        let bd_text = breakdown
            .iter()
            .map(|(lbl, count, bytes)| format!("{lbl}: {count} ({})", format_bytes(*bytes)))
            .collect::<Vec<_>>()
            .join("   ·   ");
        let mut bd = Dom::create_p_with_text(bd_text.as_str());
        bd.set_css("font-size: 11px; color: #e2c5b5; margin: 0;");
        card.add_child(bd);

        let mut ordered_preview: Vec<&UnifiedSession> = sessions_ref.iter().collect();
        ordered_preview.sort_by_key(|s| (s.modified, s.id.as_str()));
        for s in ordered_preview.iter().take(6) {
            let mut row = Dom::create_p_with_text(
                format!(
                    "  • {} [{}] {} — {}",
                    s.modified.format("%Y-%m-%d"),
                    s.source.label(),
                    format_bytes(s.size_bytes),
                    s.title
                )
                .as_str(),
            );
            row.set_css("font-size: 11px; color: #e8dcd4; margin: 0; line-height: 1.35;");
            card.add_child(row);
        }
        if ordered_preview.len() > 6 {
            let mut more = Dom::create_p_with_text(
                format!(
                    "  … and {} more newer session(s)",
                    ordered_preview.len() - 6
                )
                .as_str(),
            );
            more.set_css("font-size: 11px; color: #c7a999; margin: 0;");
            card.add_child(more);
        }

        let warn_text = if is_git {
            format!(
                "Nothing has been pushed or deleted yet. Confirming 'Push & Delete Local' frees {}.",
                format_bytes(total_bytes)
            )
        } else {
            "Nothing has been written or deleted yet. Local originals stay untouched.".to_string()
        };
        let mut warn = Dom::create_p_with_text(warn_text.as_str());
        warn.set_css("font-size: 11px; color: #ffd9b3; margin: 2px 0 4px 0;");
        card.add_child(warn);

        let mut btns = Dom::create_div();
        btns.set_css("display: flex; flex-direction: row; flex-wrap: wrap; gap: 6px;");
        if is_git {
            btns.add_child(action_btn(
                "Confirm: Push & Delete Local",
                "#8a2e2e",
                "#ffe8e8",
                data_handle.clone(),
                on_confirm_pending,
            ));
            btns.add_child(action_btn(
                "Push Only (Keep Local)",
                "#2f5c35",
                "#e8f7e6",
                data_handle.clone(),
                on_confirm_git_keep_local,
            ));
        } else {
            btns.add_child(action_btn(
                "Confirm: Write .zip",
                "#2f5c35",
                "#e8f7e6",
                data_handle.clone(),
                on_confirm_pending,
            ));
        }
        btns.add_child(action_btn(
            "Cancel",
            "#2a332c",
            "#dceade",
            data_handle.clone(),
            on_cancel_pending,
        ));
        card.add_child(btns);
        main_pane.add_child(card);
    }

    // Selected session header
    if let Some(sel) = state.selected_idx.and_then(|i| state.sessions.get(i)) {
        let scolor = source_color(sel.source);
        let mut hdr = Dom::create_div();
        hdr.set_css(
            format!(
                "padding: 10px 16px; border-left: 3px solid {scolor}; border-bottom: 1px solid #1e2b21;"
            )
            .as_str(),
        );
        let mut h_title =
            Dom::create_p_with_text(format!("● {} — {}", sel.source.label(), sel.title).as_str());
        h_title.set_css(
            format!("font-size: 13px; font-weight: bold; color: {scolor}; margin: 0 0 2px 0;")
                .as_str(),
        );
        hdr.add_child(h_title);
        let mut h_meta = Dom::create_p_with_text(
            format!(
                "{}  ·  {} ({} file(s))  ·  {}",
                sel.path.display(),
                format_bytes(sel.size_bytes),
                sel.file_count,
                sel.modified.format("%Y-%m-%d %H:%M UTC")
            )
            .as_str(),
        );
        h_meta.set_css("font-size: 11px; color: #839b87; margin: 0;");
        hdr.add_child(h_meta);
        main_pane.add_child(hdr);
    }

    if state.show_qr_dialog
        && let Some(ref offer) = state.pairing_offer_text
    {
        let mut qr_card = Dom::create_div();
        qr_card.set_css(
            "display: flex; flex-direction: row; gap: 16px; align-items: flex-start; \
             padding: 14px 16px; margin: 12px 16px 0 16px; background-color: #141f17; \
             border: 1px solid #35543c; border-radius: 8px;",
        );
        if let Some(ref symbol) = state.pairing_qr {
            qr_card.add_child(render_qr_dom(symbol, 4));
        }
        let mut info = Dom::create_div();
        info.set_css("display: flex; flex-direction: column; gap: 6px; flex-grow: 1;");
        let mut h = Dom::create_p_with_text("Pair Device — Direct iroh LAN (no relay)");
        h.set_css("font-size: 13px; font-weight: bold; color: #d8f4db; margin: 0;");
        info.add_child(h);
        let mut meta = Dom::create_p_with_text(
            format!(
                "ALPN: {KRAUT_ALPN}  ·  Relay: {}  ·  Offer (azrv2):",
                state.relay_spec.label()
            )
            .as_str(),
        );
        meta.set_css("font-size: 11px; color: #8ec797; margin: 0;");
        info.add_child(meta);
        if state.pairing_qr.is_none() {
            let mut note = Dom::create_p_with_text(
                "Offer exceeds QR v10-M limit (213 bytes) — paste the text below on your phone.",
            );
            note.set_css("font-size: 11px; color: #f2c98a; margin: 0;");
            info.add_child(note);
        }
        let mut txt = Dom::create_p_with_text(offer.as_str());
        txt.set_css(
            "font-family: monospace; font-size: 10px; color: #cfe6d2; margin: 0; \
             padding: 8px; background-color: #0e1610; border: 1px solid #263829; \
             border-radius: 4px; word-break: break-all;",
        );
        info.add_child(txt);
        info.add_child(action_btn(
            "Close QR",
            "#2a392e",
            "#dceade",
            data_handle.clone(),
            on_close_qr_dialog,
        ));
        qr_card.add_child(info);
        main_pane.add_child(qr_card);
    }

    // Embedded ephemeral <webview> popup (reusing Azul's origin-checked navigation guard)
    if let Some(ref url) = state.popup_url {
        let mut popup_bar = Dom::create_div();
        popup_bar.set_css(
            "display: flex; flex-direction: row; justify-content: space-between; \
             align-items: center; padding: 6px 12px; background-color: #18221a; \
             border-bottom: 1px solid #2d4232;",
        );
        let mut lbl = Dom::create_p_with_text(format!("Ephemeral Popup · {url}").as_str());
        lbl.set_css("font-size: 11px; color: #b7d7ba; margin: 0;");
        popup_bar.add_child(lbl);
        popup_bar.add_child(action_btn(
            "Close Popup",
            "#4f2424",
            "#ffd6d6",
            data_handle.clone(),
            on_close_popup,
        ));
        main_pane.add_child(popup_bar);

        let mut webview = Dom::create_webview(url.as_str());
        webview.set_css("flex-grow: 1; width: 100%; min-height: 360px;");
        webview.add_callback(
            EventFilter::Component(ComponentEventFilter::WebViewNavigationRequested),
            data_handle.clone(),
            on_popup_nav,
        );
        main_pane.add_child(webview);
    } else {
        // Scrollable rich Markdown + decoded base64 image conversation preview
        let mut preview = render_parsed_session_dom(&state.preview_parsed);
        preview.set_css(
            "flex-grow: 1; overflow-y: auto; padding: 14px 20px; display: flex; \
             flex-direction: column; gap: 8px;",
        );
        main_pane.add_child(preview);
    }

    // Dual-sidebar shell: Azul Titlebar (window is NoTitle) + Sidebar kit + SplitPane(session_list, main_pane)
    let titlebar = Titlebar::create(azul::str::String::from(
        "Kraut Code — Sessions & Archive Hub",
    ))
    .dom();
    let split = SplitPane::create(SplitDirection::Horizontal, session_list_pane, main_pane).dom();

    let mut content_row = Dom::create_div();
    content_row.set_css("display: flex; flex-direction: row; flex-grow: 1; min-height: 0;");
    content_row.add_child(nav_sidebar);
    content_row.add_child(split);

    let mut body = Dom::create_body();
    body.set_css(
        format!(
            "display: flex; flex-direction: column; height: 100%; width: 100%; margin: 0; \
             background-color: #0d120e; font-family: {CALMET_STACK};"
        )
        .as_str(),
    );
    body.add_child(titlebar);
    body.add_child(content_row);
    body
}

/// Renders an `azlin-appkit` [`QrCode`] using its `dark_runs` helper (mirroring `azul_appkit::ui::qr_dom`).
fn render_qr_dom(symbol: &QrCode, module: usize) -> Dom {
    let side = symbol.size() * module;
    let quiet = 4 * module;
    let mut rows = Dom::create_div();
    rows.set_css(
        format!(
            "display: flex; flex-direction: column; flex-shrink: 0; width: {side}px; \
             padding: {quiet}px; background-color: #ffffff; border-radius: 4px;"
        )
        .as_str(),
    );
    for y in 0..symbol.size() {
        let mut row = Dom::create_div();
        row.set_css(
            format!(
                "display: flex; flex-direction: row; flex-shrink: 0; width: {side}px; height: {module}px;"
            )
            .as_str(),
        );
        let mut at = 0;
        for (start, len) in symbol.dark_runs(y) {
            if start > at {
                let mut spacer = Dom::create_div();
                spacer.set_css(
                    format!(
                        "flex-shrink: 0; width: {}px; height: {module}px;",
                        (start - at) * module
                    )
                    .as_str(),
                );
                row.add_child(spacer);
            }
            let mut run = Dom::create_div();
            run.set_css(
                format!(
                    "flex-shrink: 0; width: {}px; height: {module}px; background-color: #000000;",
                    len * module
                )
                .as_str(),
            );
            row.add_child(run);
            at = start + len;
        }
        rows.add_child(row);
    }
    rows
}

fn render_parsed_session_dom(preview: &ParsedSessionPreview) -> Dom {
    let mut container = Dom::create_div();
    container.set_css("display: flex; flex-direction: column; gap: 8px;");

    for block in &preview.blocks {
        match block {
            ParsedSessionBlock::Turn { role, markdown } => {
                let is_user = role.eq_ignore_ascii_case("user");
                let accent = if is_user { "#eb8252" } else { "#8de08b" };
                let bg = if is_user { "#181412" } else { "#111914" };
                let mut card = Dom::create_div();
                card.set_css(
                    format!(
                        "background-color: {bg}; border-left: 3px solid {accent}; \
                         border-radius: 6px; padding: 10px 14px; display: flex; \
                         flex-direction: column; gap: 4px;"
                    )
                    .as_str(),
                );
                let mut badge = Dom::create_p_with_text(role.to_ascii_uppercase().as_str());
                badge.set_css(
                    format!(
                        "font-size: 10px; font-weight: bold; letter-spacing: 0.08em; \
                         color: {accent}; margin: 0 0 2px 0;"
                    )
                    .as_str(),
                );
                card.add_child(badge);
                card.add_child(render_markdown_dom(markdown));
                container.add_child(card);
            }
            ParsedSessionBlock::Thinking(t) => {
                let mut card = Dom::create_div();
                card.set_css(
                    "background-color: #14171a; border-left: 2px solid #6b7280; \
                     padding: 6px 12px; border-radius: 4px;",
                );
                let mut lbl = Dom::create_p_with_text(
                    format!(
                        "∴ Thinking ({} chars): {}",
                        t.len(),
                        t.lines().next().unwrap_or("")
                    )
                    .as_str(),
                );
                lbl.set_css(
                    "font-size: 11px; font-style: italic; color: #9aa3ad; margin: 0; line-height: 1.4;",
                );
                card.add_child(lbl);
                container.add_child(card);
            }
            ParsedSessionBlock::ToolCall { name, summary } => {
                let mut row = Dom::create_div();
                row.set_css(
                    "background-color: #121c18; border: 1px solid #24382d; \
                     border-radius: 5px; padding: 6px 10px;",
                );
                let mut p = Dom::create_p_with_text(format!("● {name}({summary})").as_str());
                p.set_css(
                    "font-family: monospace; font-size: 11px; color: #9ee0a4; margin: 0; \
                     line-height: 1.35;",
                );
                row.add_child(p);
                container.add_child(row);
            }
            ParsedSessionBlock::ToolResult { output, is_error } => {
                let border = if *is_error { "#703030" } else { "#243529" };
                let fg = if *is_error { "#ffb4b4" } else { "#b9cbbd" };
                let mut box_div = Dom::create_div();
                box_div.set_css(
                    format!(
                        "background-color: #0e1410; border: 1px solid {border}; \
                         border-radius: 5px; padding: 6px 10px;"
                    )
                    .as_str(),
                );
                let mut pre = Dom::create_p_with_text(output.as_str());
                pre.set_css(
                    format!(
                        "font-family: monospace; font-size: 11px; color: {fg}; \
                         margin: 0; white-space: pre-wrap; line-height: 1.35;"
                    )
                    .as_str(),
                );
                box_div.add_child(pre);
                container.add_child(box_div);
            }
            ParsedSessionBlock::Image {
                media_type,
                bytes,
                size_bytes,
            } => {
                let mut img_card = Dom::create_div();
                img_card.set_css(
                    "background-color: #141a15; border: 1px solid #2c4030; \
                     border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 4px;",
                );
                let mut caption = Dom::create_p_with_text(
                    format!(
                        "Image · {media_type} · {}",
                        format_bytes(*size_bytes as u64)
                    )
                    .as_str(),
                );
                caption.set_css("font-size: 10px; color: #9ec5a2; margin: 0;");
                img_card.add_child(caption);
                let decoded =
                    match RawImage::decode_image_bytes_any(U8VecRef::from(bytes.as_slice())) {
                        ResultRawImageDecodeImageError::Ok(raw) => raw
                            .thumbnail(MAX_IMAGE_THUMB_PX, 720)
                            .into_option()
                            .and_then(|t| ImageRef::create_rawimage(t).into_option()),
                        ResultRawImageDecodeImageError::Err(_) => None,
                    };
                if let Some(img_ref) = decoded {
                    let mut img_dom = Dom::create_image(img_ref);
                    img_dom.set_css("max-width: 100%; border-radius: 4px;");
                    img_card.add_child(img_dom);
                } else {
                    let mut fallback = Dom::create_p_with_text("(unable to decode inline image)");
                    fallback.set_css("font-size: 11px; color: #b59a8a; margin: 0;");
                    img_card.add_child(fallback);
                }
                container.add_child(img_card);
            }
            ParsedSessionBlock::ImagePlaceholder {
                media_type,
                size_bytes,
                note,
            } => {
                let mut ph = Dom::create_p_with_text(
                    format!(
                        "[Image · {media_type} · {} · {note}]",
                        format_bytes(*size_bytes as u64)
                    )
                    .as_str(),
                );
                ph.set_css(
                    "font-family: monospace; font-size: 11px; color: #9cb29f; \
                     padding: 6px 10px; background-color: #131a15; border-radius: 4px; margin: 0;",
                );
                container.add_child(ph);
            }
            ParsedSessionBlock::Note(n) => {
                let mut p = Dom::create_p_with_text(n.as_str());
                p.set_css(
                    "font-size: 11px; color: #9ab29d; margin: 0; white-space: pre-wrap; line-height: 1.4;",
                );
                container.add_child(p);
            }
        }
    }

    if preview.truncated {
        let mut note = Dom::create_p_with_text(
            format!(
                "… preview capped at first 80 turns ({} inline image(s) seen, {} decoded) for fast scrolling.",
                preview.total_images_seen, preview.decoded_images
            )
            .as_str(),
        );
        note.set_css("font-size: 11px; font-style: italic; color: #8fa692; margin: 6px 0 0 0;");
        container.add_child(note);
    }

    container
}

fn render_markdown_dom(text: &str) -> Dom {
    let mut container = Dom::create_div();
    container.set_css("display: flex; flex-direction: column; gap: 3px;");
    let mut in_code = false;
    let mut code_buf: Vec<&str> = Vec::new();
    let flush_code = |container: &mut Dom, buf: &mut Vec<&str>| {
        if buf.is_empty() {
            return;
        }
        let mut box_div = Dom::create_div();
        box_div.set_css(
            "background-color: #0e1410; border: 1px solid #263529; border-radius: 6px; \
             padding: 8px 10px; margin: 3px 0;",
        );
        let mut pre = Dom::create_p_with_text(buf.join("\n").as_str());
        pre.set_css(
            "font-family: monospace; font-size: 11px; color: #cbe7cb; margin: 0; \
             white-space: pre-wrap; line-height: 1.4;",
        );
        box_div.add_child(pre);
        container.add_child(box_div);
        buf.clear();
    };

    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                flush_code(&mut container, &mut code_buf);
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code_buf.push(raw);
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            let mut hr = Dom::create_div();
            hr.set_css("height: 1px; background-color: #2a3c2d; margin: 6px 0;");
            container.add_child(hr);
        } else if let Some(heading) = trimmed.strip_prefix('#') {
            let level = trimmed.bytes().take_while(|b| *b == b'#').count();
            let size = match level {
                1 => "16px",
                2 => "14px",
                _ => "13px",
            };
            let level_stripped = heading.trim_start_matches('#').trim_start();
            let mut h = Dom::create_p_with_text(level_stripped);
            h.set_css(
                format!(
                    "font-size: {size}; font-weight: bold; color: #9de8a0; \
                     margin: 6px 0 2px 0; line-height: 1.35;"
                )
                .as_str(),
            );
            container.add_child(h);
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            let mut bq = Dom::create_p_with_text(q);
            bq.set_css(
                "font-size: 12px; font-style: italic; color: #a9c0ac; \
                 border-left: 2px solid #4d6b52; padding-left: 10px; margin: 2px 0; line-height: 1.45;",
            );
            container.add_child(bq);
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let li = render_inline_md_row(
                "• ",
                item,
                "font-size: 12px; line-height: 1.5; color: #e2ede3; margin: 0 0 2px 12px;",
            );
            container.add_child(li);
        } else if !trimmed.is_empty() {
            let p = render_inline_md_row(
                "",
                raw,
                "font-size: 12px; line-height: 1.5; color: #e2ede3; margin: 0 0 3px 0;",
            );
            container.add_child(p);
        }
    }
    flush_code(&mut container, &mut code_buf);
    container
}

fn render_inline_md_row(prefix: &str, text: &str, base_css: &str) -> Dom {
    let mut row = Dom::create_div();
    row.set_css(
        format!("display: flex; flex-direction: row; flex-wrap: wrap; {base_css}").as_str(),
    );
    if !prefix.is_empty() {
        let mut bullet = Dom::create_span_with_text(prefix);
        bullet.set_css("color: #8de08b; font-weight: bold; margin-right: 4px;");
        row.add_child(bullet);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut buf = String::new();
    let mut i = 0usize;
    let flush = |row: &mut Dom, buf: &mut String| {
        if !buf.is_empty() {
            row.add_child(Dom::create_span_with_text(std::mem::take(buf).as_str()));
        }
    };
    while i < chars.len() {
        if chars[i] == '`'
            && let Some(end) = chars[i + 1..].iter().position(|c| *c == '`')
        {
            flush(&mut row, &mut buf);
            let code: String = chars[i + 1..i + 1 + end].iter().collect();
            let mut span = Dom::create_code_with_text(code.as_str());
            span.set_css(
                "font-family: monospace; font-size: 11px; color: #bae2b2; \
                 background-color: #1c281e; padding: 0 3px; border-radius: 3px;",
            );
            row.add_child(span);
            i += 2 + end;
            continue;
        }
        if i + 1 < chars.len()
            && chars[i] == '*'
            && chars[i + 1] == '*'
            && let Some(end) = chars[i + 2..].windows(2).position(|w| w == ['*', '*'])
        {
            flush(&mut row, &mut buf);
            let bold: String = chars[i + 2..i + 2 + end].iter().collect();
            let mut span = Dom::create_strong_with_text(bold.as_str());
            span.set_css("font-weight: bold; color: #f4f2ec;");
            row.add_child(span);
            i += 4 + end;
            continue;
        }
        if chars[i] == '*'
            && chars.get(i + 1).is_some_and(|c| !c.is_whitespace())
            && let Some(end) = chars[i + 1..].iter().position(|c| *c == '*')
            && end > 0
        {
            flush(&mut row, &mut buf);
            let italic: String = chars[i + 1..i + 1 + end].iter().collect();
            let mut span = Dom::create_em_with_text(italic.as_str());
            span.set_css("font-style: italic; color: #e2ede3;");
            row.add_child(span);
            i += 2 + end;
            continue;
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush(&mut row, &mut buf);
    row
}

pub fn run_gui() {
    let mut config = AppConfig::create();
    config.add_font("Calmet UI", CALMET_REGULAR.to_vec());
    config.add_font("Calmet UI", CALMET_ITALIC.to_vec());
    config.set_theme_font(azul::str::String::from(CALMET_STACK));

    let app = App::create(RefAny::new(AppState::empty()), config);
    let mut window = WindowCreateOptions::create(layout);
    window.window_state.title = "Kraut Code — Sessions & Archive Hub".into();
    window.window_state.size.dimensions = LogicalSize::create(1240.0, 760.0);
    // Start background scanning off the main thread right after the window opens.
    window.create_callback = Some(Callback::create(on_window_created)).into();
    // Disable native OS titlebar — app draws Azul's Titlebar widget.
    window.window_state.flags.decorations = WindowDecorations::NoTitle;
    // Explicitly disable GPU acceleration — pure CPU software rendering via azul cpurender.
    window.window_state.renderer_options.hw_accel = HwAcceleration::Disabled;
    app.run(window);
}
