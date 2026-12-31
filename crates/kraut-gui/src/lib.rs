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
    callbacks::{
        CallbackType, ComboBoxOnSelectCallbackType, ComboBoxOnTextInputCallbackType,
        TextInputOnTextInputCallbackType, TimerCallbackInfo, TimerCallbackReturn,
        WriteBackCallbackType,
    },
    component::ComponentEventFilter,
    dom::WebViewEvent,
    error::ResultRawImageDecodeImageError,
    image::{ImageRef, RawImage},
    iroh::IrohRelayMode,
    option::{OptionThreadSendMsg, OptionWebViewEvent},
    prelude::*,
    speech::{HeardStatus, Speech},
    str::String as AzString,
    task::{
        Thread, ThreadId, ThreadReceiveMsg, ThreadReceiver, ThreadSendMsg, ThreadSender,
        ThreadWriteBackMsg, Timer, TimerId,
    },
    time::{Duration, SystemTimeDiff},
    vec::{StringVec, U8VecRef},
    widgets::{
        Alert, AlertKind, Button, ButtonType, Card, ComboBox, ComboBoxState, DatePickerState,
        DateRangePicker, DateRangePickerEvent, DateRangePickerView, OnTextInputReturn, ProgressBar,
        Sidebar, SidebarEvent, SidebarEventKind, SidebarRow, SidebarSection, SplitDirection,
        SplitPane, TextInput, TextInputState, TextInputValid, Titlebar,
    },
    window::{HwAcceleration, WindowDecorations},
};
use azul_review_link::iroh_link::{IrohLink, IrohOptions};
use azul_review_link::link::Link;
use chrono::{Datelike, Utc};
use kraut_config::{
    EffortLevel, SettingSource, Settings, canonical_provider_id, parse_model_spec_with_custom,
};
use kraut_core::{
    CompanionHostEvent, CompanionHostState, ContentBlock, DetectedGitHost, DiskOverview,
    GitBackupProgress, GitHost, KRAUT_ALPN, Message, ParsedSessionBlock, ParsedSessionPreview,
    ProviderRegistry, QrCode, RelaySpec, RemoteSessionSummary, Role, SessionSource, StreamDelta,
    StreamRequest, UnifiedSession, archive_sessions_with_report, azlin_backup_status,
    backup_sessions_to_git, backup_sessions_to_git_with_progress, companion_state_path,
    compute_disk_overview, default_archive_dir, detect_git_hosts, filter_and_sort_oldest_first,
    format_bytes, generate_pairing_offer, parse_iso_date_utc, read_office_as_markdown,
    read_session_parsed, save_pairing_offer, scan_all_sessions,
};
use std::collections::{BTreeSet, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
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
        SessionSource::ClaudeCode => "#b85020",
        SessionSource::Antigravity => "#6c42c2",
        SessionSource::GeminiCli => "#2062cc",
        SessionSource::Codex => "#1c7c48",
        SessionSource::OpenCode => "#0e7c72",
        SessionSource::Kimi => "#b8303e",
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
        host: GitHost,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Chat,
    SessionPreview,
    Subagents,
    TasksWatchers,
    StorageArchive,
}

#[derive(Debug, Clone)]
struct ChatEntry {
    role: Role,
    markdown: String,
    thinking: String,
    stopped: bool,
    is_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubagentStatus {
    Running,
    Done,
    Cancelled,
    Error,
}

#[derive(Clone)]
struct SubagentRun {
    id: u64,
    thread_id: ThreadId,
    cancel: Arc<AtomicBool>,
    model: String,
    prompt: String,
    output: String,
    status: SubagentStatus,
    started_at: std::time::Instant,
    finished_elapsed_secs: Option<f32>,
}

#[derive(Clone)]
struct ActiveTask {
    id: ThreadId,
    label: String,
    started_at: std::time::Instant,
    cancel: Option<Arc<AtomicBool>>,
}

const DEFAULT_MODEL_FALLBACKS: &[&str] = &[
    "anthropic/claude-haiku-4-5",
    "anthropic/claude-sonnet-4-5",
    "openrouter/anthropic/claude-sonnet-4",
    "groq/llama-3.3-70b-versatile",
    "gemini/gemini-2.5-flash",
    "ollama/qwen3-coder",
];

#[derive(Debug, Clone, Default)]
struct ModelCatalog {
    options: Vec<String>,
    configured_providers: BTreeSet<String>,
    default_provider: Option<String>,
    custom_provider_ids: HashSet<String>,
}

fn load_model_catalog(cwd: &std::path::Path) -> ModelCatalog {
    let registry = build_provider_registry(cwd);
    let default_provider = registry.default_provider().map(str::to_string);
    let custom_provider_ids = registry.providers_file().custom_ids();
    let providers = registry.list_providers();
    let mut configured = BTreeSet::new();
    let mut first: Vec<String> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    for p in providers {
        if p.configured {
            configured.insert(canonical_provider_id(&p.id));
        }
        for m in p.models {
            let spec = format!("{}/{m}", p.id);
            if p.configured {
                if !first.contains(&spec) {
                    first.push(spec);
                }
            } else if !rest.contains(&spec) {
                rest.push(spec);
            }
        }
    }
    first.extend(rest);
    if first.is_empty() {
        first = DEFAULT_MODEL_FALLBACKS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
    }
    ModelCatalog {
        options: first,
        configured_providers: configured,
        default_provider,
        custom_provider_ids,
    }
}

fn build_provider_registry(cwd: &std::path::Path) -> ProviderRegistry {
    let settings = Settings::load_merged(
        cwd,
        &[
            SettingSource::User,
            SettingSource::Project,
            SettingSource::Local,
        ],
        None,
    )
    .map(|(s, _)| s)
    .unwrap_or_default();
    ProviderRegistry::new(cwd, settings)
}

fn provider_for_spec(
    spec: &str,
    default_provider: Option<&str>,
    custom_ids: &HashSet<String>,
) -> String {
    let (prov, _) = parse_model_spec_with_custom(spec, default_provider, custom_ids);
    canonical_provider_id(&prov)
}

fn to_string_vec(items: &[String]) -> StringVec {
    items
        .iter()
        .map(|s| AzString::from(s.as_str()))
        .collect::<Vec<_>>()
        .into()
}

struct AppState {
    active_view: ActiveView,
    cwd: std::path::PathBuf,
    sessions: Vec<UnifiedSession>,
    overview: DiskOverview,
    git_hosts: Vec<DetectedGitHost>,
    filter: Option<SessionSource>,
    selected_idx: Option<usize>,
    preview_doc_header: Option<(String, String)>,
    preview_parsed: ParsedSessionPreview,
    preview_image_cache: Vec<Option<ImageRef>>,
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
    active_preview_thread: Option<ThreadId>,
    active_scan_thread: Option<ThreadId>,
    active_tasks: Vec<ActiveTask>,
    monitor_timer_active: bool,
    // Chat & model state
    model_options: Vec<String>,
    configured_providers: BTreeSet<String>,
    default_provider: Option<String>,
    custom_provider_ids: HashSet<String>,
    model_user_picked: bool,
    chat_model: String,
    chat_input: String,
    chat_messages: Vec<ChatEntry>,
    chat_streaming: bool,
    chat_stream_buf: String,
    chat_thinking_buf: String,
    chat_request_id: u64,
    chat_thread_id: Option<ThreadId>,
    chat_cancel: Option<Arc<AtomicBool>>,
    // Subagents state
    subagent_model: String,
    subagent_input: String,
    subagent_next_id: u64,
    subagents: Vec<SubagentRun>,
}

impl AppState {
    /// Instant zero-I/O startup state so the window paints in <10 ms while background
    /// Azul `Thread` workers scan local session stores, detect git hosts, and load models.
    fn empty() -> Self {
        let archive_dir = default_archive_dir();
        let today = Utc::now().date_naive();
        let date_picker_view = DateRangePickerView::create(today.year() as u32, today.month());
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let default_models: Vec<String> = DEFAULT_MODEL_FALLBACKS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let initial_model = default_models
            .first()
            .cloned()
            .unwrap_or_else(|| "anthropic/claude-haiku-4-5".to_string());
        Self {
            active_view: ActiveView::Chat,
            cwd,
            sessions: Vec::new(),
            overview: DiskOverview::default(),
            git_hosts: Vec::new(),
            filter: None,
            selected_idx: None,
            preview_doc_header: None,
            preview_parsed: ParsedSessionPreview {
                blocks: vec![ParsedSessionBlock::Note(
                    "Select any conversation in the sidebar to inspect its rendered Markdown and images.".to_string(),
                )],
                ..Default::default()
            },
            preview_image_cache: Vec::new(),
            status_message: "Scanning local session stores and models in background…".to_string(),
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
            active_preview_thread: None,
            active_scan_thread: None,
            active_tasks: Vec::new(),
            monitor_timer_active: false,
            model_options: default_models,
            configured_providers: BTreeSet::new(),
            default_provider: None,
            custom_provider_ids: HashSet::new(),
            model_user_picked: false,
            chat_model: initial_model.clone(),
            chat_input: String::new(),
            chat_messages: Vec::new(),
            chat_streaming: false,
            chat_stream_buf: String::new(),
            chat_thinking_buf: String::new(),
            chat_request_id: 0,
            chat_thread_id: None,
            chat_cancel: None,
            subagent_model: initial_model,
            subagent_input: String::new(),
            subagent_next_id: 1,
            subagents: Vec::new(),
        }
    }

    fn open_view(&mut self, view: ActiveView) {
        self.active_view = view;
        self.popup_url = None;
    }

    fn apply_scan_result(
        &mut self,
        sessions: Vec<UnifiedSession>,
        git_hosts: Vec<DetectedGitHost>,
        catalog: ModelCatalog,
    ) {
        let prev_key = self
            .selected_idx
            .and_then(|i| self.sessions.get(i))
            .map(|s| (s.source, s.id.clone()));
        self.overview = compute_disk_overview(&sessions);
        self.git_hosts = git_hosts;
        self.sessions = sessions;
        self.pending_action = None;
        if !catalog.options.is_empty() {
            self.model_options = catalog.options;
        }
        self.configured_providers = catalog.configured_providers;
        self.default_provider = catalog.default_provider;
        self.custom_provider_ids = catalog.custom_provider_ids;
        if !self.model_user_picked
            && !self.chat_streaming
            && self.running_subagent_count() == 0
            && let Some(first_model) = self.model_options.first()
        {
            self.chat_model = first_model.clone();
            self.subagent_model = first_model.clone();
        }
        self.scanning = false;
        if let Some((prev_src, prev_id)) = prev_key {
            if let Some(new_idx) = self
                .sessions
                .iter()
                .position(|s| s.source == prev_src && s.id == prev_id)
            {
                self.selected_idx = Some(new_idx);
            } else {
                self.selected_idx = None;
                if self.preview_doc_header.is_none() {
                    self.preview_parsed = ParsedSessionPreview {
                        blocks: vec![ParsedSessionBlock::Note(
                            "Previously selected conversation is no longer present on disk. Pick another conversation in the sidebar.".to_string(),
                        )],
                        ..Default::default()
                    };
                    self.preview_image_cache.clear();
                }
            }
        } else {
            self.selected_idx = None;
        }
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
            "Loaded {} session(s) ({}) · {} configured provider(s){host_note}",
            self.overview.total_sessions,
            format_bytes(self.overview.total_bytes),
            self.configured_providers.len()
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
        self.active_tasks.retain(|t| t.id != id);
        if self.active_scan_thread == Some(id) {
            self.active_scan_thread = None;
        }
        if self.active_preview_thread == Some(id) {
            self.active_preview_thread = None;
        }
    }

    fn running_subagent_count(&self) -> usize {
        self.subagents
            .iter()
            .filter(|s| s.status == SubagentStatus::Running)
            .count()
    }

    fn stop_active_chat(&mut self, info: &mut CallbackInfo, mark_stopped: bool) {
        if let Some(cancel) = self.chat_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(tid) = self.chat_thread_id.take() {
            info.remove_thread(tid);
            self.remove_task(tid);
        }
        self.chat_request_id = self.chat_request_id.wrapping_add(1);
        if self.chat_streaming && mark_stopped {
            let partial = std::mem::take(&mut self.chat_stream_buf);
            let thinking = std::mem::take(&mut self.chat_thinking_buf);
            if !partial.is_empty() || !thinking.is_empty() {
                self.chat_messages.push(ChatEntry {
                    role: Role::Assistant,
                    markdown: partial,
                    thinking,
                    stopped: true,
                    is_error: false,
                });
            }
        } else {
            self.chat_stream_buf.clear();
            self.chat_thinking_buf.clear();
        }
        self.chat_streaming = false;
    }

    fn cancel_task_by_id(&mut self, id: ThreadId, info: &mut CallbackInfo) {
        if self.chat_thread_id == Some(id) {
            self.stop_active_chat(info, true);
            return;
        }
        if let Some(pos) = self.active_tasks.iter().position(|t| t.id == id) {
            let task = self.active_tasks.remove(pos);
            if let Some(cancel) = task.cancel {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        info.remove_thread(id);
        if self.active_scan_thread == Some(id) {
            self.active_scan_thread = None;
            self.scanning = false;
        }
        if self.active_preview_thread == Some(id) {
            self.active_preview_thread = None;
            self.preview_loading = false;
            self.preview_request_id = self.preview_request_id.wrapping_add(1);
            self.preview_parsed = ParsedSessionPreview {
                blocks: vec![ParsedSessionBlock::Note(
                    "Preview loading cancelled.".to_string(),
                )],
                ..Default::default()
            };
            self.preview_image_cache.clear();
        }
        for sub in &mut self.subagents {
            if sub.thread_id == id && sub.status == SubagentStatus::Running {
                sub.cancel.store(true, Ordering::Relaxed);
                sub.status = SubagentStatus::Cancelled;
                sub.finished_elapsed_secs = Some(sub.started_at.elapsed().as_secs_f32());
            }
        }
    }
}

struct ScanJob {
    thread_id: ThreadId,
    cwd: std::path::PathBuf,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct ScanComplete {
    thread_id: ThreadId,
    sessions: Vec<UnifiedSession>,
    git_hosts: Vec<DetectedGitHost>,
    catalog: ModelCatalog,
}

extern "C" fn scan_sessions_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, cwd, on_done)) = init
        .downcast_ref::<ScanJob>()
        .map(|j| (j.thread_id, j.cwd.clone(), j.on_done))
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
    let catalog = load_model_catalog(&cwd);
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(ScanComplete {
            thread_id,
            sessions,
            git_hosts,
            catalog,
        }),
    )));
}

extern "C" fn on_scan_complete(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(res) = msg.downcast_ref::<ScanComplete>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(res.thread_id);
        d.apply_scan_result(res.sessions, res.git_hosts, res.catalog);
        return Update::RefreshDom;
    }
    Update::DoNothing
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

fn decode_preview_images(preview: &ParsedSessionPreview) -> Vec<Option<ImageRef>> {
    let mut cache = Vec::new();
    for block in &preview.blocks {
        if let ParsedSessionBlock::Image { bytes, .. } = block {
            let decoded = match RawImage::decode_image_bytes_any(U8VecRef::from(bytes.as_slice())) {
                ResultRawImageDecodeImageError::Ok(raw) => raw
                    .thumbnail(MAX_IMAGE_THUMB_PX, 720)
                    .into_option()
                    .and_then(|t| ImageRef::create_rawimage(t).into_option()),
                ResultRawImageDecodeImageError::Err(_) => None,
            };
            cache.push(decoded);
        }
    }
    cache
}

extern "C" fn on_preview_loaded(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(res) = msg.downcast_ref::<PreviewLoaded>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(res.thread_id);
        // Drop stale slow parses if the user clicked a newer session meanwhile.
        if res.request_id == d.preview_request_id {
            d.preview_loading = false;
            d.preview_image_cache = decode_preview_images(&res.preview);
            d.preview_parsed = res.preview;
            return Update::RefreshDom;
        }
    }
    Update::DoNothing
}

fn spawn_scan(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let tid = ThreadId::unique();
    let cwd = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        if let Some(old_tid) = d.active_scan_thread.take() {
            info.remove_thread(old_tid);
            d.remove_task(old_tid);
        }
        d.scanning = true;
        d.active_scan_thread = Some(tid);
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: "Scanning sessions, git hosts & models".to_string(),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        d.status_message = "Scanning local session stores and models in background…".to_string();
        d.cwd.clone()
    };
    let job = ScanJob {
        thread_id: tid,
        cwd,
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
        if let Some(old_tid) = d.active_preview_thread.take() {
            info.remove_thread(old_tid);
            d.remove_task(old_tid);
        }
        d.preview_request_id = d.preview_request_id.wrapping_add(1);
        d.preview_loading = true;
        d.preview_doc_header = None;
        d.preview_image_cache.clear();
        d.active_preview_thread = Some(tid);
        let short_id: String = session.id.chars().take(12).collect();
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: format!("Parsing {short_id}"),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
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

// ---- Chat & Subagent off-main-thread streaming workers ----

struct ChatJob {
    thread_id: ThreadId,
    request_id: u64,
    cwd: std::path::PathBuf,
    model_spec: String,
    history: Vec<Message>,
    cancel: Arc<AtomicBool>,
    on_delta: WriteBackCallbackType,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct ChatDeltaMsg {
    request_id: u64,
    delta: StreamDelta,
}

#[derive(Debug, Clone)]
struct ChatDoneMsg {
    thread_id: ThreadId,
    request_id: u64,
    model_spec: String,
    result: Result<String, String>,
    cancelled: bool,
}

extern "C" fn chat_worker(mut init: RefAny, mut sender: ThreadSender, mut recv: ThreadReceiver) {
    let Some(job) = init.downcast_ref::<ChatJob>().map(|j| {
        (
            j.thread_id,
            j.request_id,
            j.cwd.clone(),
            j.model_spec.clone(),
            j.history.clone(),
            Arc::clone(&j.cancel),
            j.on_delta,
            j.on_done,
        )
    }) else {
        return;
    };
    let (thread_id, request_id, cwd, model_spec, history, cancel, on_delta, on_done) = job;
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) || cancel.load(Ordering::Relaxed)
    {
        return;
    }
    let registry = build_provider_registry(&cwd);
    let (provider, model_id) = match registry.resolve(&model_spec, Vec::new()) {
        Ok(pair) => pair,
        Err(e) => {
            let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
                on_done,
                RefAny::new(ChatDoneMsg {
                    thread_id,
                    request_id,
                    model_spec,
                    result: Err(e.to_string()),
                    cancelled: false,
                }),
            )));
            return;
        }
    };
    let system = "You are Kraut Code, a concise, helpful coding assistant. Format responses in clean Markdown.";
    let req = StreamRequest::new(&model_id, system, &history, &[], EffortLevel::Medium);
    let mut accumulated = String::new();
    let mut terminated = false;
    let res = provider.stream_message_blocking(
        &req,
        |delta| {
            if let StreamDelta::Text(ref t) = delta {
                accumulated.push_str(t);
            }
            let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
                on_delta,
                RefAny::new(ChatDeltaMsg { request_id, delta }),
            )));
        },
        || {
            if cancel.load(Ordering::Relaxed) {
                return true;
            }
            if matches!(
                recv.recv(),
                OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
            ) {
                terminated = true;
                return true;
            }
            false
        },
    );
    let was_cancelled = cancel.load(Ordering::Relaxed)
        || terminated
        || matches!(res, Err(kraut_core::ProviderError::Cancelled));
    let outcome = match res {
        Ok(resp) => {
            if accumulated.is_empty() {
                let text = resp
                    .content
                    .iter()
                    .filter_map(|b| match b {
                        ContentBlock::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Ok(text)
            } else {
                Ok(accumulated)
            }
        }
        Err(e) => Err(e.to_string()),
    };
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(ChatDoneMsg {
            thread_id,
            request_id,
            model_spec,
            result: outcome,
            cancelled: was_cancelled,
        }),
    )));
}

extern "C" fn on_chat_delta(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(ev) = msg.downcast_ref::<ChatDeltaMsg>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if ev.request_id != d.chat_request_id || !d.chat_streaming {
            return Update::DoNothing;
        }
        match ev.delta {
            StreamDelta::Text(t) => d.chat_stream_buf.push_str(&t),
            StreamDelta::Thinking(t) => d.chat_thinking_buf.push_str(&t),
        }
        if d.active_view == ActiveView::Chat {
            return Update::RefreshDom;
        }
    }
    Update::DoNothing
}

extern "C" fn on_chat_done(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(fin) = msg.downcast_ref::<ChatDoneMsg>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(fin.thread_id);
        if fin.request_id != d.chat_request_id {
            return Update::DoNothing;
        }
        d.chat_thread_id = None;
        d.chat_cancel = None;
        d.chat_streaming = false;
        let streamed = std::mem::take(&mut d.chat_stream_buf);
        let thinking = std::mem::take(&mut d.chat_thinking_buf);
        match fin.result {
            Ok(full) => {
                let text = if full.trim().is_empty() {
                    streamed
                } else {
                    full
                };
                if !text.trim().is_empty() || !thinking.is_empty() {
                    d.chat_messages.push(ChatEntry {
                        role: Role::Assistant,
                        markdown: text,
                        thinking,
                        stopped: fin.cancelled,
                        is_error: false,
                    });
                }
                d.status_message = if fin.cancelled {
                    "Chat stream stopped.".to_string()
                } else {
                    format!("Reply complete ({}).", fin.model_spec)
                };
            }
            Err(err) => {
                if fin.cancelled {
                    if !streamed.is_empty() || !thinking.is_empty() {
                        d.chat_messages.push(ChatEntry {
                            role: Role::Assistant,
                            markdown: streamed,
                            thinking,
                            stopped: true,
                            is_error: false,
                        });
                    }
                    d.status_message = "Chat stream cancelled.".to_string();
                } else {
                    d.chat_messages.push(ChatEntry {
                        role: Role::Assistant,
                        markdown: err.clone(),
                        thinking,
                        stopped: false,
                        is_error: true,
                    });
                    d.status_message = format!("Chat error: {err}");
                }
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct SubagentJob {
    subagent_id: u64,
    thread_id: ThreadId,
    cwd: std::path::PathBuf,
    model_spec: String,
    prompt: String,
    cancel: Arc<AtomicBool>,
    on_delta: WriteBackCallbackType,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct SubagentDeltaMsg {
    subagent_id: u64,
    delta: String,
}

#[derive(Debug, Clone)]
struct SubagentDoneMsg {
    subagent_id: u64,
    thread_id: ThreadId,
    result: Result<String, String>,
    cancelled: bool,
}

extern "C" fn subagent_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some(job) = init.downcast_ref::<SubagentJob>().map(|j| {
        (
            j.subagent_id,
            j.thread_id,
            j.cwd.clone(),
            j.model_spec.clone(),
            j.prompt.clone(),
            Arc::clone(&j.cancel),
            j.on_delta,
            j.on_done,
        )
    }) else {
        return;
    };
    let (subagent_id, thread_id, cwd, model_spec, prompt, cancel, on_delta, on_done) = job;
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) || cancel.load(Ordering::Relaxed)
    {
        return;
    }
    let registry = build_provider_registry(&cwd);
    let (provider, model_id) = match registry.resolve(&model_spec, Vec::new()) {
        Ok(pair) => pair,
        Err(e) => {
            let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
                on_done,
                RefAny::new(SubagentDoneMsg {
                    subagent_id,
                    thread_id,
                    result: Err(e.to_string()),
                    cancelled: false,
                }),
            )));
            return;
        }
    };
    let system =
        "You are a focused Kraut Code subagent. Complete the delegated task concisely in Markdown.";
    let msgs = vec![Message::user_text(prompt)];
    let req = StreamRequest::new(&model_id, system, &msgs, &[], EffortLevel::Medium);
    let mut accumulated = String::new();
    let mut terminated = false;
    let res = provider.stream_message_blocking(
        &req,
        |delta| {
            if let StreamDelta::Text(t) = delta {
                accumulated.push_str(&t);
                let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
                    on_delta,
                    RefAny::new(SubagentDeltaMsg {
                        subagent_id,
                        delta: t,
                    }),
                )));
            }
        },
        || {
            if cancel.load(Ordering::Relaxed) {
                return true;
            }
            if matches!(
                recv.recv(),
                OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
            ) {
                terminated = true;
                return true;
            }
            false
        },
    );
    let was_cancelled = cancel.load(Ordering::Relaxed)
        || terminated
        || matches!(res, Err(kraut_core::ProviderError::Cancelled));
    let outcome = match res {
        Ok(_) => Ok(accumulated),
        Err(e) => Err(e.to_string()),
    };
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(SubagentDoneMsg {
            subagent_id,
            thread_id,
            result: outcome,
            cancelled: was_cancelled,
        }),
    )));
}

extern "C" fn on_subagent_delta(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(ev) = msg.downcast_ref::<SubagentDeltaMsg>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>()
        && let Some(sub) = d.subagents.iter_mut().find(|s| s.id == ev.subagent_id)
        && sub.status == SubagentStatus::Running
    {
        sub.output.push_str(&ev.delta);
        if d.active_view == ActiveView::Subagents {
            return Update::RefreshDom;
        }
    }
    Update::DoNothing
}

extern "C" fn on_subagent_done(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(fin) = msg.downcast_ref::<SubagentDoneMsg>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(fin.thread_id);
        if let Some(sub) = d.subagents.iter_mut().find(|s| s.id == fin.subagent_id) {
            if sub.status == SubagentStatus::Cancelled {
                return Update::DoNothing;
            }
            sub.finished_elapsed_secs = Some(sub.started_at.elapsed().as_secs_f32());
            match fin.result {
                Ok(out) => {
                    if sub.output.is_empty() {
                        sub.output = out;
                    }
                    sub.status = if fin.cancelled {
                        SubagentStatus::Cancelled
                    } else {
                        SubagentStatus::Done
                    };
                }
                Err(e) => {
                    if fin.cancelled {
                        sub.status = SubagentStatus::Cancelled;
                    } else {
                        if !sub.output.is_empty() {
                            sub.output.push_str("\n\n");
                        }
                        sub.output.push_str(&format!("Error: {e}"));
                        sub.status = SubagentStatus::Error;
                    }
                }
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_chat_model_select(
    mut data: RefAny,
    _info: CallbackInfo,
    state: ComboBoxState,
) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let picked = state.text.as_str().trim().to_string();
        if !picked.is_empty() {
            d.chat_model = picked.clone();
            d.model_user_picked = true;
            d.status_message = format!("Model selected: {picked}");
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_chat_model_typed(
    mut data: RefAny,
    _info: CallbackInfo,
    state: ComboBoxState,
) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.chat_model = state.text.as_str().trim().to_string();
        d.model_user_picked = true;
    }
    Update::DoNothing
}

extern "C" fn on_chat_input(
    mut data: RefAny,
    _info: CallbackInfo,
    state: TextInputState,
) -> OnTextInputReturn {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.chat_input = state.get_text().as_str().to_string();
    }
    OnTextInputReturn {
        update: Update::DoNothing,
        valid: TextInputValid::Yes,
    }
}

extern "C" fn on_send_chat(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let spec = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        if d.chat_streaming {
            d.status_message = "Wait for current reply or click Stop first.".to_string();
            return Update::RefreshDom;
        }
        if d.chat_model.trim().is_empty() {
            d.status_message = "Select or enter a model first.".to_string();
            return Update::RefreshDom;
        }
        let prompt = d.chat_input.trim().to_string();
        if prompt.is_empty() {
            d.status_message = "Type a message first.".to_string();
            return Update::RefreshDom;
        }
        d.chat_input.clear();
        d.chat_messages.push(ChatEntry {
            role: Role::User,
            markdown: prompt,
            thinking: String::new(),
            stopped: false,
            is_error: false,
        });
        // Coalesce consecutive User messages (e.g. after an error or stopped-empty turn)
        // so strict APIs always see alternating User / Assistant turns.
        let mut history: Vec<Message> = Vec::new();
        for m in d
            .chat_messages
            .iter()
            .filter(|m| !m.is_error && !m.markdown.is_empty())
        {
            if let Some(last) = history.last_mut()
                && last.role == m.role
                && m.role == Role::User
                && let Some(ContentBlock::Text { text }) = last.content.first_mut()
            {
                text.push_str("\n\n");
                text.push_str(&m.markdown);
            } else {
                history.push(Message {
                    role: m.role,
                    content: vec![ContentBlock::Text {
                        text: m.markdown.clone(),
                    }],
                });
            }
        }
        let tid = ThreadId::unique();
        let cancel = Arc::new(AtomicBool::new(false));
        d.chat_request_id = d.chat_request_id.wrapping_add(1);
        let req_id = d.chat_request_id;
        d.chat_streaming = true;
        d.chat_stream_buf.clear();
        d.chat_thinking_buf.clear();
        d.chat_thread_id = Some(tid);
        d.chat_cancel = Some(Arc::clone(&cancel));
        let task_label = format!("Chat ({})", d.chat_model);
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: task_label,
            started_at: std::time::Instant::now(),
            cancel: Some(Arc::clone(&cancel)),
        });
        d.status_message = format!("Streaming from {}…", d.chat_model);
        (
            tid,
            req_id,
            d.cwd.clone(),
            d.chat_model.clone(),
            history,
            cancel,
        )
    };
    let (tid, request_id, cwd, model_spec, history, cancel) = spec;
    let job = ChatJob {
        thread_id: tid,
        request_id,
        cwd,
        model_spec,
        history,
        cancel,
        on_delta: on_chat_delta,
        on_done: on_chat_done,
    };
    info.add_thread(tid, Thread::create(RefAny::new(job), data, chat_worker));
    Update::RefreshDom
}

extern "C" fn on_stop_chat(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.stop_active_chat(&mut info, true);
        d.status_message = "Stopped active chat stream.".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_new_chat(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if d.chat_streaming {
            d.stop_active_chat(&mut info, false);
        }
        d.chat_messages.clear();
        d.chat_input.clear();
        d.open_view(ActiveView::Chat);
        d.status_message = "Started a new chat.".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_subagent_model_select(
    mut data: RefAny,
    _info: CallbackInfo,
    state: ComboBoxState,
) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let picked = state.text.as_str().trim().to_string();
        if !picked.is_empty() {
            d.subagent_model = picked;
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_subagent_model_typed(
    mut data: RefAny,
    _info: CallbackInfo,
    state: ComboBoxState,
) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.subagent_model = state.text.as_str().trim().to_string();
    }
    Update::DoNothing
}

extern "C" fn on_subagent_input(
    mut data: RefAny,
    _info: CallbackInfo,
    state: TextInputState,
) -> OnTextInputReturn {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.subagent_input = state.get_text().as_str().to_string();
    }
    OnTextInputReturn {
        update: Update::DoNothing,
        valid: TextInputValid::Yes,
    }
}

extern "C" fn on_spawn_subagent(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let spec = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        let prompt = d.subagent_input.trim().to_string();
        if d.subagent_model.trim().is_empty() {
            d.status_message = "Select or enter a subagent model first.".to_string();
            return Update::RefreshDom;
        }
        if prompt.is_empty() {
            d.status_message = "Enter a subagent task prompt first.".to_string();
            return Update::RefreshDom;
        }
        d.subagent_input.clear();
        let sub_id = d.subagent_next_id;
        d.subagent_next_id = d.subagent_next_id.wrapping_add(1);
        let tid = ThreadId::unique();
        let cancel = Arc::new(AtomicBool::new(false));
        let model = d.subagent_model.clone();
        d.subagents.push(SubagentRun {
            id: sub_id,
            thread_id: tid,
            cancel: Arc::clone(&cancel),
            model: model.clone(),
            prompt: prompt.clone(),
            output: String::new(),
            status: SubagentStatus::Running,
            started_at: std::time::Instant::now(),
            finished_elapsed_secs: None,
        });
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: format!("Subagent #{sub_id} ({model})"),
            started_at: std::time::Instant::now(),
            cancel: Some(Arc::clone(&cancel)),
        });
        d.status_message = format!("Spawned subagent #{sub_id} on {model}.");
        (sub_id, tid, d.cwd.clone(), model, prompt, cancel)
    };
    let (subagent_id, tid, cwd, model_spec, prompt, cancel) = spec;
    let job = SubagentJob {
        subagent_id,
        thread_id: tid,
        cwd,
        model_spec,
        prompt,
        cancel,
        on_delta: on_subagent_delta,
        on_done: on_subagent_done,
    };
    info.add_thread(tid, Thread::create(RefAny::new(job), data, subagent_worker));
    Update::RefreshDom
}

extern "C" fn on_clear_finished_subagents(mut data: RefAny, _info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.subagents.retain(|s| s.status == SubagentStatus::Running);
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct TaskCancelRef {
    app: RefAny,
    thread_id: ThreadId,
}

extern "C" fn on_cancel_one_task(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let Some((mut app_ref, tid)) = data
        .downcast_ref::<TaskCancelRef>()
        .map(|r| (r.app.clone(), r.thread_id))
    else {
        return Update::DoNothing;
    };
    if let Some(mut d) = app_ref.downcast_mut::<AppState>() {
        d.cancel_task_by_id(tid, &mut info);
        d.status_message = "Sent terminate signal to background task.".to_string();
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_back_to_chat(mut data: RefAny, _info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.open_view(ActiveView::Chat);
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_monitor_tick(mut data: RefAny, _info: TimerCallbackInfo) -> TimerCallbackReturn {
    let Some(d) = data.downcast_mut::<AppState>() else {
        return TimerCallbackReturn::terminate_unchanged();
    };
    let needs_elapsed_tick = !d.active_tasks.is_empty()
        && matches!(
            d.active_view,
            ActiveView::Subagents | ActiveView::TasksWatchers
        );
    if needs_elapsed_tick
        || (d.job_running && d.active_view == ActiveView::StorageArchive)
        || (d.running_subagent_count() > 0 && d.active_view == ActiveView::Subagents)
    {
        return TimerCallbackReturn::continue_and_refresh_dom();
    }
    TimerCallbackReturn::continue_unchanged()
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
            .with_interval(Duration::System(SystemTimeDiff::from_secs(1)));
        info.add_timer(TimerId::unique(), timer);
    }
    spawn_scan(data, info)
}

extern "C" fn on_cancel_all_tasks(mut data: RefAny, mut info: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        let ids: Vec<ThreadId> = d.active_tasks.iter().map(|t| t.id).collect();
        for tid in ids {
            d.cancel_task_by_id(tid, &mut info);
        }
        d.active_scan_thread = None;
        d.scanning = false;
        d.preview_loading = false;
        d.status_message = "Sent terminate signal to all background tasks.".to_string();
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
    thread_id: ThreadId,
    language: String,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct VoiceHeard {
    thread_id: ThreadId,
    text: Option<String>,
    why: String,
}

extern "C" fn voice_listen_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, language, on_done)) = init
        .downcast_ref::<VoiceListenRequest>()
        .map(|r| (r.thread_id, r.language.clone(), r.on_done))
    else {
        return;
    };
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let heard = Speech::listen_blocking(language.as_str(), 12_000);
    let reply = if matches!(heard.status, HeardStatus::Heard) {
        VoiceHeard {
            thread_id,
            text: Some(heard.text.as_str().to_string()),
            why: String::new(),
        }
    } else {
        VoiceHeard {
            thread_id,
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
    let Some(heard) = msg.downcast_ref::<VoiceHeard>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(heard.thread_id);
        d.voice_listening = false;
        match heard.text {
            Some(text) if !text.trim().is_empty() => {
                let cleaned = text.trim().to_string();
                d.voice_transcript = cleaned.clone();
                if d.active_view == ActiveView::Subagents {
                    if d.subagent_input.trim().is_empty() {
                        d.subagent_input = cleaned.clone();
                    } else {
                        d.subagent_input.push(' ');
                        d.subagent_input.push_str(&cleaned);
                    }
                    d.status_message = format!("Voice heard (Subagent prompt): \"{cleaned}\"");
                } else {
                    if d.chat_input.trim().is_empty() {
                        d.chat_input = cleaned.clone();
                    } else {
                        d.chat_input.push(' ');
                        d.chat_input.push_str(&cleaned);
                    }
                    let where_lbl = if d.active_view == ActiveView::Chat && d.popup_url.is_none() {
                        ""
                    } else {
                        " (added to Chat)"
                    };
                    d.status_message = format!("Voice heard{where_lbl}: \"{cleaned}\"");
                }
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
    let tid = ThreadId::unique();
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        if d.voice_listening {
            return Update::DoNothing;
        }
        d.voice_listening = true;
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: "Voice dictation (Speech API)".to_string(),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        d.status_message = "Listening via Azul Speech (up to 12s)…".to_string();
    }
    let request = VoiceListenRequest {
        thread_id: tid,
        language: String::new(),
        on_done: on_voice_heard,
    };
    info.add_thread(
        tid,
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
                            d.open_view(ActiveView::StorageArchive);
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
            d.open_view(ActiveView::StorageArchive);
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

struct OfficeDocJob {
    thread_id: ThreadId,
    request_id: u64,
    path: std::path::PathBuf,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct OfficeDocLoaded {
    thread_id: ThreadId,
    request_id: u64,
    path: std::path::PathBuf,
    result: Result<String, String>,
}

extern "C" fn office_doc_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, request_id, path, on_done)) = init
        .downcast_ref::<OfficeDocJob>()
        .map(|j| (j.thread_id, j.request_id, j.path.clone(), j.on_done))
    else {
        return;
    };
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let result = read_office_as_markdown(&path).map_err(|e| e.to_string());
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(OfficeDocLoaded {
            thread_id,
            request_id,
            path,
            result,
        }),
    )));
}

extern "C" fn on_office_doc_loaded(
    mut data: RefAny,
    mut msg: RefAny,
    _info: CallbackInfo,
) -> Update {
    let Some(res) = msg.downcast_ref::<OfficeDocLoaded>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(res.thread_id);
        if res.request_id != d.preview_request_id {
            return Update::DoNothing;
        }
        d.preview_loading = false;
        match res.result {
            Ok(md) => {
                let title = res
                    .path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Document")
                    .to_string();
                d.selected_idx = None;
                d.preview_doc_header = Some((title, res.path.display().to_string()));
                d.preview_image_cache.clear();
                d.preview_parsed = ParsedSessionPreview {
                    blocks: vec![ParsedSessionBlock::Turn {
                        role: "document".to_string(),
                        markdown: md,
                    }],
                    ..Default::default()
                };
                d.status_message = format!("Opened {} via azlin-office-core.", res.path.display());
            }
            Err(e) => {
                d.preview_doc_header = None;
                d.preview_parsed = ParsedSessionPreview {
                    blocks: vec![ParsedSessionBlock::Note(format!(
                        "Failed to open {}: {e}",
                        res.path.display()
                    ))],
                    ..Default::default()
                };
                d.status_message = format!("Failed to open {}: {e}", res.path.display());
            }
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_open_office_doc(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let spec = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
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
        let tid = ThreadId::unique();
        d.preview_request_id = d.preview_request_id.wrapping_add(1);
        let req_id = d.preview_request_id;
        d.selected_idx = None;
        d.preview_doc_header = Some((
            p.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Document")
                .to_string(),
            p.display().to_string(),
        ));
        d.preview_loading = true;
        d.active_preview_thread = Some(tid);
        d.preview_image_cache.clear();
        d.preview_parsed = ParsedSessionPreview {
            blocks: vec![ParsedSessionBlock::Note(format!(
                "Opening {} off the main thread…",
                p.display()
            ))],
            ..Default::default()
        };
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: format!("Opening {}", p.display()),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        d.open_view(ActiveView::SessionPreview);
        (tid, req_id, p)
    };
    let (tid, request_id, path) = spec;
    let job = OfficeDocJob {
        thread_id: tid,
        request_id,
        path,
        on_done: on_office_doc_loaded,
    };
    info.add_thread(
        tid,
        Thread::create(RefAny::new(job), data, office_doc_worker),
    );
    Update::RefreshDom
}

struct AzlinCheckJob {
    thread_id: ThreadId,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct AzlinCheckDone {
    thread_id: ThreadId,
    message: String,
}

extern "C" fn azlin_drive_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, on_done)) = init
        .downcast_ref::<AzlinCheckJob>()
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
    let st = azlin_backup_status();
    let message = if st.has_session {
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
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(AzlinCheckDone { thread_id, message }),
    )));
}

extern "C" fn on_azlin_drive_checked(
    mut data: RefAny,
    mut msg: RefAny,
    _info: CallbackInfo,
) -> Update {
    let Some(res) = msg.downcast_ref::<AzlinCheckDone>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(res.thread_id);
        d.status_message = res.message;
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_check_azlin_drive(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let tid = ThreadId::unique();
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.open_view(ActiveView::StorageArchive);
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: "Checking Azlin Drive keyring".to_string(),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        d.status_message = "Checking Azlin Drive session off the main thread…".to_string();
    }
    let job = AzlinCheckJob {
        thread_id: tid,
        on_done: on_azlin_drive_checked,
    };
    info.add_thread(
        tid,
        Thread::create(RefAny::new(job), data, azlin_drive_worker),
    );
    Update::RefreshDom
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

extern "C" fn on_archive_selected(mut data: RefAny, mut info: CallbackInfo) -> Update {
    let spec = {
        let Some(mut d) = data.downcast_mut::<AppState>() else {
            return Update::DoNothing;
        };
        d.open_view(ActiveView::StorageArchive);
        if d.job_running {
            d.status_message = "Another archive job is already running.".to_string();
            return Update::RefreshDom;
        }
        let Some(idx) = d.selected_idx else {
            d.status_message =
                "No session selected — click a conversation in the sidebar first.".to_string();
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
        let total_bytes = session.size_bytes;
        let tid = ThreadId::unique();
        d.job_running = true;
        d.job_progress_pct = 15.0;
        d.job_stage = "ZIPPING".to_string();
        d.job_destination = dest.display().to_string();
        d.job_log.clear();
        let msg = format!(
            "Archiving selected session '{}' ({}) -> {} (local copy kept)",
            session.title,
            format_bytes(total_bytes),
            dest.display()
        );
        d.status_message = msg.clone();
        d.push_job_log(msg);
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: format!("Zipping {short_id}"),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        (tid, dest, vec![session], total_bytes)
    };
    let (thread_id, dest, sessions, total_bytes) = spec;
    let job = ZipBackupJob {
        thread_id,
        dest,
        sessions,
        total_bytes,
        on_done: on_zip_job_done,
    };
    info.add_thread(
        thread_id,
        Thread::create(RefAny::new(job), data, zip_backup_worker),
    );
    Update::RefreshDom
}

extern "C" fn on_backup_git_cleanup(mut data: RefAny, _: CallbackInfo) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.open_view(ActiveView::StorageArchive);
        if d.job_running {
            d.status_message = "Another archive job is already running.".to_string();
            return Update::RefreshDom;
        }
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
                    host,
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
        d.open_view(ActiveView::StorageArchive);
        if d.job_running {
            d.status_message = "Another archive job is already running.".to_string();
            return Update::RefreshDom;
        }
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
        if d.show_date_picker {
            d.open_view(ActiveView::StorageArchive);
        }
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
        d.pending_action = None;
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
        d.pending_action = None;
        if let Some(r) = ev.view.range.into_option() {
            let mut from_s = picker_state_to_iso(r.start);
            let mut to_s = picker_state_to_iso(r.end);
            if from_s > to_s {
                std::mem::swap(&mut from_s, &mut to_s);
            }
            d.date_from = parse_iso_date_utc(&from_s, false);
            d.date_to = parse_iso_date_utc(&to_s, true);
            d.date_range_label = Some(format!("{from_s} → {to_s}"));
            let count = d.filtered_indices().len();
            d.status_message =
                format!("Date filter: {from_s} → {to_s} ({count} session(s), oldest first)");
        } else {
            d.date_from = None;
            d.date_to = None;
            d.date_range_label = None;
            d.status_message = "Date filter cleared (showing all dates, oldest first).".to_string();
        }
        return Update::RefreshDom;
    }
    Update::DoNothing
}

struct GitBackupJob {
    thread_id: ThreadId,
    host: GitHost,
    repo_name: String,
    sessions: Vec<UnifiedSession>,
    delete_local: bool,
    on_progress: WriteBackCallbackType,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct GitJobFinished {
    thread_id: ThreadId,
    delete_local: bool,
    result: Result<kraut_core::GitBackupReport, String>,
}

extern "C" fn git_backup_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, host, repo_name, sessions, delete_local, on_progress, on_done)) =
        init.downcast_ref::<GitBackupJob>().map(|j| {
            (
                j.thread_id,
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
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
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
            thread_id,
            delete_local,
            result: res,
        }),
    )));
}

extern "C" fn on_backup_progress(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(ev) = msg
        .downcast_ref::<GitBackupProgress>()
        .map(|r| (*r).clone())
    else {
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
    let Some(fin) = msg.downcast_ref::<GitJobFinished>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    let should_rescan = if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(fin.thread_id);
        d.job_running = false;
        match fin.result {
            Ok(rep) => {
                d.job_progress_pct = 100.0;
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
    thread_id: ThreadId,
    dest: std::path::PathBuf,
    sessions: Vec<UnifiedSession>,
    total_bytes: u64,
    on_done: WriteBackCallbackType,
}

#[derive(Debug, Clone)]
struct ZipJobFinished {
    thread_id: ThreadId,
    total_bytes: u64,
    result: Result<kraut_core::ArchiveReport, String>,
}

extern "C" fn zip_backup_worker(
    mut init: RefAny,
    mut sender: ThreadSender,
    mut recv: ThreadReceiver,
) {
    let Some((thread_id, dest, sessions, total_bytes, on_done)) =
        init.downcast_ref::<ZipBackupJob>().map(|j| {
            (
                j.thread_id,
                j.dest.clone(),
                j.sessions.clone(),
                j.total_bytes,
                j.on_done,
            )
        })
    else {
        return;
    };
    if matches!(
        recv.recv(),
        OptionThreadSendMsg::Some(ThreadSendMsg::TerminateThread)
    ) {
        return;
    }
    let ordered = filter_and_sort_oldest_first(&sessions, None, None);
    let res = archive_sessions_with_report(&ordered, &dest, true).map_err(|e| e.to_string());
    let _ = sender.send(ThreadReceiveMsg::WriteBack(ThreadWriteBackMsg::create(
        on_done,
        RefAny::new(ZipJobFinished {
            thread_id,
            total_bytes,
            result: res,
        }),
    )));
}

extern "C" fn on_zip_job_done(mut data: RefAny, mut msg: RefAny, _info: CallbackInfo) -> Update {
    let Some(fin) = msg.downcast_ref::<ZipJobFinished>().map(|r| (*r).clone()) else {
        return Update::DoNothing;
    };
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.remove_task(fin.thread_id);
        d.job_running = false;
        match fin.result {
            Ok(rep) => {
                d.job_progress_pct = 100.0;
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
            host,
            repo_name,
            sessions,
            ..
        }) = d.pending_action.take()
        else {
            return Update::DoNothing;
        };
        let ordered = filter_and_sort_oldest_first(&sessions, None, None);
        let tid = ThreadId::unique();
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
        d.active_tasks.push(ActiveTask {
            id: tid,
            label: format!("Git backup -> '{repo_name}'"),
            started_at: std::time::Instant::now(),
            cancel: None,
        });
        (tid, host, repo_name, ordered)
    };
    let (thread_id, host, repo_name, sessions) = job_spec;
    let job = GitBackupJob {
        thread_id,
        host,
        repo_name,
        sessions,
        delete_local,
        on_progress: on_backup_progress,
        on_done: on_git_job_done,
    };
    info.add_thread(
        thread_id,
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
            let tid = ThreadId::unique();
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
                d.active_tasks.push(ActiveTask {
                    id: tid,
                    label: format!("Zipping {} session(s)", sessions.len()),
                    started_at: std::time::Instant::now(),
                    cancel: None,
                });
            }
            let job = ZipBackupJob {
                thread_id: tid,
                dest,
                sessions,
                total_bytes,
                on_done: on_zip_job_done,
            };
            info.add_thread(
                tid,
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

fn std_btn(label: &str, kind: ButtonType, data: RefAny, cb: CallbackType) -> Dom {
    Button::with_type(azul::str::String::from(label), kind)
        .with_on_click(data, cb)
        .dom()
}

fn wrap_card(content: Dom) -> Dom {
    let mut wrap = Dom::create_div();
    wrap.set_css("margin: 10px 14px 0 14px;");
    wrap.add_child(Card::create(content).dom());
    wrap
}

const TAG_VIEW_CHAT: usize = 100;
const TAG_VIEW_SUBAGENTS: usize = 101;
const TAG_VIEW_TASKS: usize = 102;
const TAG_VIEW_STORAGE: usize = 103;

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

fn set_active_view(mut data: RefAny, view: ActiveView) -> Update {
    if let Some(mut d) = data.downcast_mut::<AppState>() {
        d.open_view(view);
        return Update::RefreshDom;
    }
    Update::DoNothing
}

extern "C" fn on_sidebar_event(data: RefAny, info: CallbackInfo, ev: SidebarEvent) -> Update {
    if ev.kind != SidebarEventKind::RowClicked {
        return Update::DoNothing;
    }
    match ev.tag {
        TAG_VIEW_CHAT => set_active_view(data, ActiveView::Chat),
        TAG_VIEW_SUBAGENTS => set_active_view(data, ActiveView::Subagents),
        TAG_VIEW_TASKS => set_active_view(data, ActiveView::TasksWatchers),
        TAG_VIEW_STORAGE => set_active_view(data, ActiveView::StorageArchive),
        TAG_FILTER_ALL => set_source_filter(data, None),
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
        d.pending_action = None;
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
        d.preview_doc_header = None;
        d.open_view(ActiveView::SessionPreview);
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

    // ---- 1. Left Navigation Sidebar (AzWorkspace structure via Azul's native Sidebar kit) ----
    let chat_badge = if state.chat_streaming {
        "live".to_string()
    } else if !state.chat_messages.is_empty() {
        state.chat_messages.len().to_string()
    } else {
        String::new()
    };
    let running_subs = state.running_subagent_count();
    let sub_badge = if running_subs > 0 {
        format!("{running_subs} run")
    } else if !state.subagents.is_empty() {
        state.subagents.len().to_string()
    } else {
        String::new()
    };
    let task_count = state.active_tasks.len();
    let task_badge = if task_count > 0 {
        task_count.to_string()
    } else {
        String::new()
    };
    let workspace_section = SidebarSection::create(azul::str::String::from("Workspace"))
        .with_row(
            SidebarRow::create(azul::str::String::from("Chat"))
                .with_badge(azul::str::String::from(chat_badge))
                .with_selected(state.active_view == ActiveView::Chat)
                .with_tag(TAG_VIEW_CHAT),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Subagents"))
                .with_badge(azul::str::String::from(sub_badge))
                .with_selected(state.active_view == ActiveView::Subagents)
                .with_tag(TAG_VIEW_SUBAGENTS),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Tasks & Watchers"))
                .with_badge(azul::str::String::from(task_badge))
                .with_selected(state.active_view == ActiveView::TasksWatchers)
                .with_tag(TAG_VIEW_TASKS),
        )
        .with_row(
            SidebarRow::create(azul::str::String::from("Storage & Archive"))
                .with_badge(azul::str::String::from(format_bytes(
                    state.overview.total_bytes,
                )))
                .with_selected(state.active_view == ActiveView::StorageArchive)
                .with_tag(TAG_VIEW_STORAGE),
        );

    let count_for = |src: Option<SessionSource>| -> String {
        let bytes: u64 = state
            .sessions
            .iter()
            .filter(|s| src.is_none_or(|f| s.source == f))
            .map(|s| s.size_bytes)
            .sum();
        format_bytes(bytes)
    };
    let sources_section = SidebarSection::create(azul::str::String::from("Sources"))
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
        .with_section(workspace_section)
        .with_section(sources_section)
        .with_section(actions_section)
        .with_on_event(data_handle.clone(), on_sidebar_event)
        .dom();

    // ---- 2. Secondary Sidebar Column (Scrollable Oldest-First Session List) ----
    let mut session_list_pane = Dom::create_div();
    session_list_pane.set_css(
        "min-width: 240px; height: 100%; background-color: #f4f1ea; \
         color: #2b2924; display: flex; flex-direction: column;",
    );
    let mut list_hdr = Dom::create_div();
    list_hdr.set_css("padding: 10px 12px; border-bottom: 1px solid #dbd6ca;");
    let mut lh_title = Dom::create_p_with_text(
        format!(
            "Sessions ({}) · oldest first",
            state.filtered_indices().len()
        )
        .as_str(),
    );
    lh_title.set_css("font-size: 12px; font-weight: bold; color: #2b2924; margin: 0 0 2px 0;");
    list_hdr.add_child(lh_title);
    let mut lh_sub = Dom::create_p_with_text(
        format!(
            "Total disk: {}  ·  {}",
            format_bytes(state.overview.total_bytes),
            state.date_range_label.as_deref().unwrap_or("all dates")
        )
        .as_str(),
    );
    lh_sub.set_css("font-size: 10px; color: #666158; margin: 0;");
    list_hdr.add_child(lh_sub);
    session_list_pane.add_child(list_hdr);

    // Scrollable session list
    let mut list = Dom::create_div();
    list.set_css("flex-grow: 1; overflow-y: auto; display: flex; flex-direction: column;");
    let filtered = state.filtered_indices();
    for idx in filtered {
        let s = &state.sessions[idx];
        let is_selected = state.selected_idx == Some(idx);
        let bg = if is_selected { "#e6e0d2" } else { "#f4f1ea" };
        let scolor = source_color(s.source);
        let mut row = Dom::create_div();
        row.set_css(
            format!(
                "padding: 10px 12px; background-color: {bg}; \
                 border-left: 3px solid {scolor}; \
                 border-bottom: 1px solid #e2ddd1; cursor: pointer;"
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
        name.set_css("font-size: 12px; color: #262420; margin: 0 0 2px 0;");
        row.add_child(name);

        let mut meta = Dom::create_p_with_text(
            format!(
                "{} file(s) · {}",
                s.file_count,
                s.modified.format("%Y-%m-%d %H:%M")
            )
            .as_str(),
        );
        meta.set_css("font-size: 10px; color: #6e695f; margin: 0;");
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

    // ---- Main Pane (AzWorkspace-mirrored views; Chat is default) ----
    let mut main_pane = Dom::create_div();
    main_pane.set_css(
        "flex-grow: 1; min-width: 0; height: 100%; background-color: #faf8f3; color: #262420; \
         display: flex; flex-direction: column;",
    );

    if !state.active_tasks.is_empty() && state.active_view != ActiveView::TasksWatchers {
        let mut task_bar = Dom::create_div();
        task_bar.set_css(
            "display: flex; flex-direction: row; justify-content: space-between; \
             align-items: center; gap: 8px; padding: 6px 14px; border-bottom: 1px solid #e2ddd1;",
        );
        let labels: Vec<String> = state
            .active_tasks
            .iter()
            .take(3)
            .map(|t| format!("{} ({:.1}s)", t.label, t.started_at.elapsed().as_secs_f32()))
            .collect();
        let extra = if state.active_tasks.len() > 3 {
            format!("  +{} more", state.active_tasks.len() - 3)
        } else {
            String::new()
        };
        task_bar.add_child(
            Alert::with_kind(
                azul::str::String::from(format!("Background: {}{extra}", labels.join("  ·  "))),
                AlertKind::Info,
            )
            .dom(),
        );
        task_bar.add_child(std_btn(
            "Cancel All",
            ButtonType::Danger,
            data_handle.clone(),
            on_cancel_all_tasks,
        ));
        main_pane.add_child(task_bar);
    }

    // Embedded ephemeral <webview> popup (reusing Azul's origin-checked navigation guard)
    if let Some(ref url) = state.popup_url {
        let mut popup_bar = Dom::create_div();
        popup_bar.set_css(
            "display: flex; flex-direction: row; justify-content: space-between; \
             align-items: center; padding: 6px 12px; background-color: #f3efe6; \
             border-bottom: 1px solid #dbd6ca;",
        );
        let mut lbl = Dom::create_p_with_text(format!("Ephemeral Popup · {url}").as_str());
        lbl.set_css("font-size: 11px; color: #403d36; margin: 0;");
        popup_bar.add_child(lbl);
        popup_bar.add_child(std_btn(
            "Close Popup",
            ButtonType::Danger,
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
        match state.active_view {
            ActiveView::Chat => main_pane.add_child(render_chat_view(&state, data_handle.clone())),
            ActiveView::SessionPreview => {
                main_pane.add_child(render_session_preview_view(&state, data_handle.clone()));
            }
            ActiveView::Subagents => {
                main_pane.add_child(render_subagents_view(&state, data_handle.clone()));
            }
            ActiveView::TasksWatchers => {
                main_pane.add_child(render_tasks_watchers_view(&state, data_handle.clone()));
            }
            ActiveView::StorageArchive => {
                main_pane.add_child(render_storage_archive_view(&state, data_handle.clone()));
            }
        }
    }

    // Dual-sidebar shell: Azul Titlebar (window is NoTitle) + Sidebar kit + SplitPane(session_list, main_pane)
    let titlebar = Titlebar::create(azul::str::String::from("Kraut Code — Workspace & Chat")).dom();
    let split = SplitPane::create(SplitDirection::Horizontal, session_list_pane, main_pane).dom();

    let mut content_row = Dom::create_div();
    content_row.set_css("display: flex; flex-direction: row; flex-grow: 1; min-height: 0;");
    content_row.add_child(nav_sidebar);
    content_row.add_child(split);

    let mut body = Dom::create_body();
    body.set_css(
        format!(
            "display: flex; flex-direction: column; height: 100%; width: 100%; margin: 0; \
             background-color: #faf8f3; font-family: {CALMET_STACK}; color: #262420;"
        )
        .as_str(),
    );
    body.add_child(titlebar);
    body.add_child(content_row);
    body
}

fn render_chat_view(state: &AppState, data_handle: RefAny) -> Dom {
    let mut view = Dom::create_div();
    view.set_css("display: flex; flex-direction: column; flex-grow: 1; min-height: 0;");

    // Top bar: ComboBox model picker + auth status + New Chat
    let mut top = Dom::create_div();
    top.set_css(
        "display: flex; flex-direction: column; gap: 6px; padding: 10px 16px; \
         background-color: #f3efe6; border-bottom: 1px solid #dbd6ca;",
    );
    let mut row = Dom::create_div();
    row.set_css(
        "display: flex; flex-direction: row; flex-wrap: wrap; align-items: center; gap: 8px;",
    );
    let mut lbl = Dom::create_p_with_text("Model:");
    lbl.set_css("font-size: 12px; font-weight: bold; color: #2c2922; margin: 0;");
    row.add_child(lbl);

    let combo = ComboBox::create_with_items(to_string_vec(&state.model_options))
        .with_text(AzString::from(state.chat_model.as_str()))
        .with_placeholder(AzString::from("provider/model"))
        .with_on_select(
            data_handle.clone(),
            on_chat_model_select as ComboBoxOnSelectCallbackType,
        )
        .with_on_text_input(
            data_handle.clone(),
            on_chat_model_typed as ComboBoxOnTextInputCallbackType,
        )
        .dom();
    let mut combo_wrap = Dom::create_div();
    combo_wrap.set_css("min-width: 260px; flex-grow: 1; max-width: 420px;");
    combo_wrap.add_child(combo);
    row.add_child(combo_wrap);

    row.add_child(std_btn(
        "New Chat",
        ButtonType::Default,
        data_handle.clone(),
        on_new_chat,
    ));
    top.add_child(row);

    let active_provider = provider_for_spec(
        &state.chat_model,
        state.default_provider.as_deref(),
        &state.custom_provider_ids,
    );
    let is_configured = state.configured_providers.contains(&active_provider);
    if !state.scanning && !is_configured {
        top.add_child(
            Alert::with_kind(
                AzString::from(format!(
                    "No key detected for '{active_provider}' — pick a configured model above or set the API key in your keyring/env."
                )),
                AlertKind::Warning,
            )
            .dom(),
        );
    }

    let mut status = Dom::create_p_with_text(state.status_message.as_str());
    status.set_css("font-size: 11px; color: #3d6342; margin: 0;");
    top.add_child(status);
    view.add_child(top);

    // Scrollable transcript
    let mut transcript = Dom::create_div();
    transcript.set_css(
        "flex-grow: 1; overflow-y: auto; padding: 14px 20px; display: flex; \
         flex-direction: column; gap: 10px;",
    );
    if state.chat_messages.is_empty() && !state.chat_streaming {
        let mut welcome = Dom::create_div();
        welcome.set_css(
            "display: flex; flex-direction: column; gap: 6px; padding: 14px 16px; \
             background-color: #f4f2ec; border-left: 3px solid #244b2c; \
             border-radius: 6px; border: 1px solid #d8d4ca;",
        );
        let mut h = Dom::create_p_with_text("Kraut Code — Ready to chat");
        h.set_css("font-size: 16px; font-weight: bold; color: #244b2c; margin: 0;");
        welcome.add_child(h);
        let mut p = Dom::create_p_with_text(
            "Select any model above, ask a question below, or click any past conversation in the sidebar to inspect its rendered Markdown and images. Heavy work (scans, previews, backups, streaming replies, and subagents) all run off the main thread.",
        );
        p.set_css("font-size: 12px; color: #3d3a33; line-height: 1.5; margin: 0;");
        welcome.add_child(p);
        transcript.add_child(welcome);
    } else {
        for entry in &state.chat_messages {
            let (accent, bg, badge_text) = if entry.is_error {
                ("#9e2a2b", "#f9ecec", "ERROR")
            } else if entry.role == Role::User {
                ("#b85020", "#f7efe6", "YOU")
            } else if entry.stopped {
                ("#8a6a1f", "#f6f2e6", "ASSISTANT (STOPPED)")
            } else {
                ("#2c6b3f", "#f4f2ec", "ASSISTANT")
            };
            let mut card = Dom::create_div();
            card.set_css(
                format!(
                    "background-color: {bg}; border-left: 3px solid {accent}; \
                     border-radius: 6px; padding: 10px 14px; display: flex; \
                     flex-direction: column; gap: 4px;"
                )
                .as_str(),
            );
            let mut badge = Dom::create_p_with_text(badge_text);
            badge.set_css(
                format!(
                    "font-size: 10px; font-weight: bold; letter-spacing: 0.08em; \
                     color: {accent}; margin: 0 0 2px 0;"
                )
                .as_str(),
            );
            card.add_child(badge);
            if !entry.thinking.is_empty() {
                let mut th = Dom::create_p_with_text(
                    format!("∴ Thinking ({} chars)", entry.thinking.len()).as_str(),
                );
                th.set_css("font-size: 11px; font-style: italic; color: #635e54; margin: 0;");
                card.add_child(th);
            }
            card.add_child(render_markdown_dom(&entry.markdown));
            transcript.add_child(card);
        }
        if state.chat_streaming {
            let mut live = Dom::create_div();
            live.set_css(
                "background-color: #f4f2ec; border-left: 3px solid #2c6b3f; \
                 border-radius: 6px; padding: 10px 14px; display: flex; \
                 flex-direction: column; gap: 4px;",
            );
            let mut badge = Dom::create_p_with_text("ASSISTANT · STREAMING…");
            badge.set_css(
                "font-size: 10px; font-weight: bold; letter-spacing: 0.08em; \
                 color: #2c6b3f; margin: 0 0 2px 0;",
            );
            live.add_child(badge);
            if !state.chat_thinking_buf.is_empty() {
                let mut th = Dom::create_p_with_text(
                    format!("∴ Thinking ({} chars)…", state.chat_thinking_buf.len()).as_str(),
                );
                th.set_css("font-size: 11px; font-style: italic; color: #635e54; margin: 0;");
                live.add_child(th);
            }
            if state.chat_stream_buf.is_empty() {
                let mut wait = Dom::create_p_with_text("Waiting for first token…");
                wait.set_css("font-size: 12px; font-style: italic; color: #635e54; margin: 0;");
                live.add_child(wait);
            } else {
                live.add_child(render_markdown_dom(&state.chat_stream_buf));
            }
            transcript.add_child(live);
        }
    }
    view.add_child(transcript);

    // Pinned composer row
    let mut composer = Dom::create_div();
    composer.set_css(
        "display: flex; flex-direction: row; align-items: center; gap: 8px; \
         padding: 10px 16px; background-color: #f3efe6; border-top: 1px solid #dbd6ca;",
    );
    let mut input_wrap = Dom::create_div();
    input_wrap.set_css("flex-grow: 1; min-width: 180px;");
    let input = TextInput::create()
        .with_text(AzString::from(state.chat_input.as_str()))
        .with_placeholder(AzString::from("Ask anything…"))
        .with_on_text_input(
            data_handle.clone(),
            on_chat_input as TextInputOnTextInputCallbackType,
        )
        .dom();
    input_wrap.add_child(input);
    composer.add_child(input_wrap);

    composer.add_child(std_btn(
        if state.voice_listening {
            "Listening…"
        } else {
            "Voice"
        },
        ButtonType::Default,
        data_handle.clone(),
        on_start_voice_dictation,
    ));
    if state.chat_streaming {
        composer.add_child(std_btn(
            "Stop",
            ButtonType::Danger,
            data_handle,
            on_stop_chat,
        ));
    } else {
        composer.add_child(std_btn(
            "Send",
            ButtonType::Primary,
            data_handle,
            on_send_chat,
        ));
    }
    view.add_child(composer);
    view
}

fn render_session_preview_view(state: &AppState, data_handle: RefAny) -> Dom {
    let mut view = Dom::create_div();
    view.set_css("display: flex; flex-direction: column; flex-grow: 1; min-height: 0;");

    let mut hdr = Dom::create_div();
    hdr.set_css(
        "display: flex; flex-direction: row; justify-content: space-between; \
         align-items: center; gap: 10px; padding: 10px 16px; \
         background-color: #f3efe6; border-bottom: 1px solid #dbd6ca;",
    );
    let mut info = Dom::create_div();
    info.set_css("display: flex; flex-direction: column; gap: 2px; min-width: 0; flex-grow: 1;");
    let is_doc = state.preview_doc_header.is_some();
    if let Some((doc_title, doc_path)) = &state.preview_doc_header {
        let mut h_title = Dom::create_p_with_text(format!("● Document — {doc_title}").as_str());
        h_title.set_css("font-size: 13px; font-weight: bold; color: #244b2c; margin: 0;");
        info.add_child(h_title);
        let mut h_meta = Dom::create_p_with_text(doc_path.as_str());
        h_meta.set_css("font-size: 11px; color: #666158; margin: 0;");
        info.add_child(h_meta);
    } else if let Some(sel) = state.selected_idx.and_then(|i| state.sessions.get(i)) {
        let scolor = source_color(sel.source);
        let mut h_title =
            Dom::create_p_with_text(format!("● {} — {}", sel.source.label(), sel.title).as_str());
        h_title.set_css(
            format!("font-size: 13px; font-weight: bold; color: {scolor}; margin: 0;").as_str(),
        );
        info.add_child(h_title);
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
        h_meta.set_css("font-size: 11px; color: #666158; margin: 0;");
        info.add_child(h_meta);
    } else {
        let mut h_title = Dom::create_p_with_text("Conversation / Document Preview");
        h_title.set_css("font-size: 13px; font-weight: bold; color: #2b2924; margin: 0;");
        info.add_child(h_title);
    }
    hdr.add_child(info);

    let mut btns = Dom::create_div();
    btns.set_css("display: flex; flex-direction: row; gap: 8px; flex-shrink: 0;");
    if !is_doc && state.selected_idx.is_some() {
        btns.add_child(std_btn(
            "Archive (.zip)",
            ButtonType::Success,
            data_handle.clone(),
            on_archive_selected,
        ));
    }
    btns.add_child(std_btn(
        "Back to Chat",
        ButtonType::Default,
        data_handle,
        on_back_to_chat,
    ));
    hdr.add_child(btns);
    view.add_child(hdr);

    let mut preview = render_parsed_session_dom(&state.preview_parsed, &state.preview_image_cache);
    preview.set_css(
        "flex-grow: 1; overflow-y: auto; padding: 14px 20px; display: flex; \
         flex-direction: column; gap: 8px;",
    );
    view.add_child(preview);
    view
}

fn render_subagents_view(state: &AppState, data_handle: RefAny) -> Dom {
    let mut view = Dom::create_div();
    view.set_css("display: flex; flex-direction: column; flex-grow: 1; min-height: 0;");

    let mut top = Dom::create_div();
    top.set_css(
        "display: flex; flex-direction: column; gap: 8px; padding: 12px 16px; \
         background-color: #f3efe6; border-bottom: 1px solid #dbd6ca;",
    );
    let mut title = Dom::create_p_with_text(
        format!(
            "Subagents  ·  {} running  ·  {} total",
            state.running_subagent_count(),
            state.subagents.len()
        )
        .as_str(),
    );
    title.set_css("font-size: 13px; font-weight: bold; color: #2b2924; margin: 0;");
    top.add_child(title);

    let mut controls = Dom::create_div();
    controls.set_css(
        "display: flex; flex-direction: row; flex-wrap: wrap; gap: 8px; align-items: center;",
    );
    let mut combo_wrap = Dom::create_div();
    combo_wrap.set_css("min-width: 240px; max-width: 340px;");
    combo_wrap.add_child(
        ComboBox::create_with_items(to_string_vec(&state.model_options))
            .with_text(AzString::from(state.subagent_model.as_str()))
            .with_placeholder(AzString::from("provider/model"))
            .with_on_select(
                data_handle.clone(),
                on_subagent_model_select as ComboBoxOnSelectCallbackType,
            )
            .with_on_text_input(
                data_handle.clone(),
                on_subagent_model_typed as ComboBoxOnTextInputCallbackType,
            )
            .dom(),
    );
    controls.add_child(combo_wrap);

    let mut task_wrap = Dom::create_div();
    task_wrap.set_css("flex-grow: 1; min-width: 200px;");
    task_wrap.add_child(
        TextInput::create()
            .with_text(AzString::from(state.subagent_input.as_str()))
            .with_placeholder(AzString::from("Delegate a background task…"))
            .with_on_text_input(
                data_handle.clone(),
                on_subagent_input as TextInputOnTextInputCallbackType,
            )
            .dom(),
    );
    controls.add_child(task_wrap);

    controls.add_child(std_btn(
        "Spawn Subagent",
        ButtonType::Primary,
        data_handle.clone(),
        on_spawn_subagent,
    ));
    if state
        .subagents
        .iter()
        .any(|s| s.status != SubagentStatus::Running)
    {
        controls.add_child(std_btn(
            "Clear Finished",
            ButtonType::Default,
            data_handle.clone(),
            on_clear_finished_subagents,
        ));
    }
    top.add_child(controls);
    view.add_child(top);

    let mut list = Dom::create_div();
    list.set_css(
        "flex-grow: 1; overflow-y: auto; padding: 12px 16px; display: flex; \
         flex-direction: column; gap: 10px;",
    );
    if state.subagents.is_empty() {
        let mut empty = Dom::create_div();
        empty.set_css("padding: 12px; display: flex; flex-direction: column; gap: 4px;");
        let mut h = Dom::create_p_with_text("No subagents launched yet");
        h.set_css("font-size: 13px; font-weight: bold; color: #2b2924; margin: 0;");
        empty.add_child(h);
        let mut p = Dom::create_p_with_text(
            "Each subagent runs on its own Azul Thread with live Timer elapsed tracking and an AtomicBool + TerminateThread kill switch so even a hung request cancels cleanly.",
        );
        p.set_css("font-size: 12px; color: #524e45; margin: 0; line-height: 1.45;");
        empty.add_child(p);
        list.add_child(Card::create(empty).dom());
    } else {
        for sub in state.subagents.iter().rev() {
            let elapsed = sub
                .finished_elapsed_secs
                .unwrap_or_else(|| sub.started_at.elapsed().as_secs_f32());
            let (status_lbl, status_color, pct) = match sub.status {
                SubagentStatus::Running => ("RUNNING", "#2062cc", ((elapsed * 12.0) % 90.0) + 10.0),
                SubagentStatus::Done => ("DONE", "#2c6b3f", 100.0),
                SubagentStatus::Cancelled => ("CANCELLED", "#8a6a1f", 0.0),
                SubagentStatus::Error => ("ERROR", "#9e2a2b", 0.0),
            };
            let mut body = Dom::create_div();
            body.set_css("display: flex; flex-direction: column; gap: 6px; padding: 10px;");
            let mut hdr = Dom::create_div();
            hdr.set_css(
                "display: flex; flex-direction: row; justify-content: space-between; \
                 align-items: center; gap: 8px;",
            );
            let mut meta = Dom::create_p_with_text(
                format!(
                    "#{}  ·  {status_lbl}  ·  {}  ·  {elapsed:.1}s",
                    sub.id, sub.model
                )
                .as_str(),
            );
            meta.set_css(
                format!("font-size: 12px; font-weight: bold; color: {status_color}; margin: 0;")
                    .as_str(),
            );
            hdr.add_child(meta);
            if sub.status == SubagentStatus::Running {
                hdr.add_child(std_btn(
                    "Kill",
                    ButtonType::Danger,
                    RefAny::new(TaskCancelRef {
                        app: data_handle.clone(),
                        thread_id: sub.thread_id,
                    }),
                    on_cancel_one_task,
                ));
            }
            body.add_child(hdr);

            let mut prompt_p = Dom::create_p_with_text(sub.prompt.as_str());
            prompt_p.set_css("font-size: 12px; color: #3a362e; margin: 0; font-style: italic;");
            body.add_child(prompt_p);
            body.add_child(ProgressBar::create(pct).dom());

            if !sub.output.is_empty() {
                body.add_child(render_markdown_dom(&sub.output));
            } else if sub.status == SubagentStatus::Running {
                let mut wait = Dom::create_p_with_text("Waiting for subagent output…");
                wait.set_css("font-size: 11px; color: #635e54; margin: 0;");
                body.add_child(wait);
            }
            list.add_child(Card::create(body).dom());
        }
    }
    view.add_child(list);
    view
}

fn render_tasks_watchers_view(state: &AppState, data_handle: RefAny) -> Dom {
    let mut view = Dom::create_div();
    view.set_css(
        "display: flex; flex-direction: column; flex-grow: 1; min-height: 0; \
         overflow-y: auto; padding: 14px 16px; gap: 10px;",
    );

    let mut hdr = Dom::create_div();
    hdr.set_css(
        "display: flex; flex-direction: row; justify-content: space-between; align-items: center;",
    );
    let mut title = Dom::create_p_with_text(
        format!(
            "Tasks & Watchers  ·  {} active thread(s)",
            state.active_tasks.len()
        )
        .as_str(),
    );
    title.set_css("font-size: 14px; font-weight: bold; color: #2b2924; margin: 0;");
    hdr.add_child(title);
    if !state.active_tasks.is_empty() {
        hdr.add_child(std_btn(
            "Cancel All",
            ButtonType::Danger,
            data_handle.clone(),
            on_cancel_all_tasks,
        ));
    }
    view.add_child(hdr);

    if state.active_tasks.is_empty() {
        view.add_child(
            Alert::with_kind(
                AzString::from("All background threads are idle."),
                AlertKind::Info,
            )
            .dom(),
        );
    } else {
        for task in &state.active_tasks {
            let mut row = Dom::create_div();
            row.set_css(
                "display: flex; flex-direction: row; justify-content: space-between; \
                 align-items: center; padding: 8px 10px; gap: 8px;",
            );
            let mut lbl = Dom::create_p_with_text(
                format!(
                    "{}  ·  {:.1}s elapsed",
                    task.label,
                    task.started_at.elapsed().as_secs_f32()
                )
                .as_str(),
            );
            lbl.set_css("font-size: 12px; color: #2b2924; margin: 0;");
            row.add_child(lbl);
            row.add_child(std_btn(
                "Cancel",
                ButtonType::Danger,
                RefAny::new(TaskCancelRef {
                    app: data_handle.clone(),
                    thread_id: task.id,
                }),
                on_cancel_one_task,
            ));
            view.add_child(Card::create(row).dom());
        }
    }

    let mut watchers = Dom::create_div();
    watchers.set_css("display: flex; flex-direction: column; gap: 4px; padding: 10px;");
    let mut wh = Dom::create_p_with_text("Timers & Watchers");
    wh.set_css("font-size: 12px; font-weight: bold; color: #2b2924; margin: 0;");
    watchers.add_child(wh);
    let mut w1 = Dom::create_p_with_text(
        format!(
            "• Background monitor timer (1s): {}",
            if state.monitor_timer_active {
                "active"
            } else {
                "stopped"
            }
        )
        .as_str(),
    );
    w1.set_css("font-size: 11px; color: #524e45; margin: 0;");
    watchers.add_child(w1);
    let mut w2 = Dom::create_p_with_text(
        format!(
            "• Companion iroh LAN poll timer (250ms): {}",
            if state.poll_timer_active {
                "active"
            } else {
                "idle (pair mobile to start)"
            }
        )
        .as_str(),
    );
    w2.set_css("font-size: 11px; color: #524e45; margin: 0;");
    watchers.add_child(w2);
    view.add_child(Card::create(watchers).dom());

    if state.job_running || !state.job_log.is_empty() {
        view.add_child(render_job_progress_card(state));
    }
    view
}

fn render_job_progress_card(state: &AppState) -> Dom {
    let mut job_card = Dom::create_div();
    job_card.set_css("display: flex; flex-direction: column; gap: 6px; padding: 8px;");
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
    job_hdr.set_css("font-size: 12px; font-weight: bold; color: #2b2924; margin: 0;");
    job_card.add_child(job_hdr);
    job_card.add_child(ProgressBar::create(state.job_progress_pct).dom());
    for line in state.job_log.iter().rev().take(8).rev() {
        let color = if line.contains("Deleting local") {
            "#9e2a2b"
        } else if line.contains("FAILED") || line.contains("error") {
            "#b85020"
        } else {
            "#403d36"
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
    wrap_card(job_card)
}

fn render_storage_archive_view(state: &AppState, data_handle: RefAny) -> Dom {
    let mut view = Dom::create_div();
    view.set_css(
        "display: flex; flex-direction: column; flex-grow: 1; min-height: 0; \
         overflow-y: auto; padding-bottom: 16px;",
    );

    // Disk Overview bar
    let mut overview_bar = Dom::create_div();
    overview_bar.set_css(
        "padding: 12px 16px; background-color: #f3efe6; border-bottom: 1px solid #dbd6ca;",
    );
    let mut ov_title = Dom::create_p_with_text("Storage Overview (Local Conversations)");
    ov_title.set_css("font-size: 12px; font-weight: bold; color: #2c2922; margin: 0 0 4px 0;");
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
    ov_text.set_css("font-size: 11px; color: #524e45; margin: 0 0 4px 0;");
    overview_bar.add_child(ov_text);

    let mut status = Dom::create_p_with_text(state.status_message.as_str());
    status.set_css("font-size: 11px; color: #3d6342; margin: 0;");
    overview_bar.add_child(status);
    if !state.voice_transcript.is_empty() {
        let mut vt =
            Dom::create_p_with_text(format!("Dictated: {}", state.voice_transcript).as_str());
        vt.set_css("font-size: 11px; color: #7a5418; margin: 4px 0 0 0;");
        overview_bar.add_child(vt);
    }
    if let Some(ref offer) = state.pairing_offer_text {
        let preview: String = offer.chars().take(72).collect();
        let mut po = Dom::create_p_with_text(format!("LAN Offer (azrv2): {preview}…").as_str());
        po.set_css("font-size: 11px; color: #205295; margin: 4px 0 0 0; font-family: monospace;");
        overview_bar.add_child(po);
    }
    let mut quick_row = Dom::create_div();
    quick_row
        .set_css("display: flex; flex-direction: row; flex-wrap: wrap; gap: 8px; margin-top: 8px;");
    quick_row.add_child(std_btn(
        if state.show_date_picker {
            "Hide Date Range"
        } else {
            "Date Range"
        },
        ButtonType::Default,
        data_handle.clone(),
        on_toggle_date_picker,
    ));
    quick_row.add_child(std_btn(
        "Backup Visible (.zip)",
        ButtonType::Success,
        data_handle.clone(),
        on_archive_all,
    ));
    if let Some(h) = state.git_hosts.first() {
        quick_row.add_child(std_btn(
            &format!("Private {} Dry Run", h.host.cli_name()),
            ButtonType::Primary,
            data_handle.clone(),
            on_backup_git_cleanup,
        ));
    }
    quick_row.add_child(std_btn(
        "Pair Mobile (LAN)",
        ButtonType::Default,
        data_handle.clone(),
        on_pair_mobile_lan,
    ));
    overview_bar.add_child(quick_row);
    view.add_child(overview_bar);

    // Azul DateRangePicker widget (filters sessions by date, always ordered oldest first)
    if state.show_date_picker {
        let mut dp_card = Dom::create_div();
        dp_card.set_css("display: flex; flex-direction: column; gap: 6px; padding: 8px;");
        let mut dp_title = Dom::create_p_with_text(
            format!(
                "Archive Date Range (oldest first)  ·  {}",
                state.date_range_label.as_deref().unwrap_or("all dates")
            )
            .as_str(),
        );
        dp_title.set_css("font-size: 12px; font-weight: bold; color: #2b2924; margin: 0;");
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
        view.add_child(wrap_card(dp_card));
    }

    // Live backup/cleanup progress card (reuses Azul's native ProgressBar + Card widgets)
    if state.job_running || !state.job_log.is_empty() {
        view.add_child(render_job_progress_card(state));
    }

    // Dry-run confirmation card (reuses Azul's native Card, Alert, and Button widgets)
    if let Some(ref pending) = state.pending_action {
        let mut card = Dom::create_div();
        card.set_css("display: flex; flex-direction: column; gap: 6px; padding: 8px;");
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
        h.set_css("font-size: 13px; font-weight: bold; color: #8c2f1b; margin: 0;");
        card.add_child(h);

        let mut tgt = Dom::create_p_with_text(
            format!(
                "{target_line}  ·  Order: oldest first  ·  Range: {}",
                state.date_range_label.as_deref().unwrap_or("all dates")
            )
            .as_str(),
        );
        tgt.set_css("font-size: 11px; color: #3a362e; margin: 0; font-family: monospace;");
        card.add_child(tgt);

        let bd_text = breakdown
            .iter()
            .map(|(lbl, count, bytes)| format!("{lbl}: {count} ({})", format_bytes(*bytes)))
            .collect::<Vec<_>>()
            .join("   ·   ");
        let mut bd = Dom::create_p_with_text(bd_text.as_str());
        bd.set_css("font-size: 11px; color: #5c564b; margin: 0;");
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
            row.set_css("font-size: 11px; color: #38342d; margin: 0; line-height: 1.35;");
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
            more.set_css("font-size: 11px; color: #6e685d; margin: 0;");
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
        card.add_child(
            Alert::with_kind(azul::str::String::from(warn_text), AlertKind::Warning).dom(),
        );

        let mut btns = Dom::create_div();
        btns.set_css("display: flex; flex-direction: row; flex-wrap: wrap; gap: 8px;");
        if is_git {
            btns.add_child(std_btn(
                "Confirm: Push & Delete Local",
                ButtonType::Danger,
                data_handle.clone(),
                on_confirm_pending,
            ));
            btns.add_child(std_btn(
                "Push Only (Keep Local)",
                ButtonType::Primary,
                data_handle.clone(),
                on_confirm_git_keep_local,
            ));
        } else {
            btns.add_child(std_btn(
                "Confirm: Write .zip",
                ButtonType::Success,
                data_handle.clone(),
                on_confirm_pending,
            ));
        }
        btns.add_child(std_btn(
            "Cancel",
            ButtonType::Default,
            data_handle.clone(),
            on_cancel_pending,
        ));
        card.add_child(btns);
        view.add_child(wrap_card(card));
    }

    if state.show_qr_dialog
        && let Some(ref offer) = state.pairing_offer_text
    {
        let mut qr_card = Dom::create_div();
        qr_card.set_css(
            "display: flex; flex-direction: row; gap: 16px; align-items: flex-start; padding: 8px;",
        );
        if let Some(ref symbol) = state.pairing_qr {
            qr_card.add_child(render_qr_dom(symbol, 4));
        }
        let mut info = Dom::create_div();
        info.set_css("display: flex; flex-direction: column; gap: 6px; flex-grow: 1;");
        let mut h = Dom::create_p_with_text("Pair Device — Direct iroh LAN (no relay)");
        h.set_css("font-size: 13px; font-weight: bold; color: #2b2924; margin: 0;");
        info.add_child(h);
        let mut meta = Dom::create_p_with_text(
            format!(
                "ALPN: {KRAUT_ALPN}  ·  Relay: {}  ·  Offer (azrv2):",
                state.relay_spec.label()
            )
            .as_str(),
        );
        meta.set_css("font-size: 11px; color: #525048; margin: 0;");
        info.add_child(meta);
        if state.pairing_qr.is_none() {
            info.add_child(
                Alert::with_kind(
                    azul::str::String::from(
                        "Offer exceeds QR v10-M limit (213 bytes) — paste the text below on your phone.",
                    ),
                    AlertKind::Warning,
                )
                .dom(),
            );
        }
        let mut txt = Dom::create_p_with_text(offer.as_str());
        txt.set_css(
            "font-family: monospace; font-size: 10px; color: #2b2924; margin: 0; \
             padding: 8px; background-color: #f3efe6; border: 1px solid #dbd6ca; \
             border-radius: 4px; word-break: break-all;",
        );
        info.add_child(txt);
        info.add_child(std_btn(
            "Close QR",
            ButtonType::Default,
            data_handle,
            on_close_qr_dialog,
        ));
        qr_card.add_child(info);
        view.add_child(wrap_card(qr_card));
    }

    // Archive directory note
    let mut dir_note = Dom::create_div();
    dir_note.set_css("padding: 10px 16px;");
    let mut p = Dom::create_p_with_text(
        format!(
            "Local zip archive directory: {}  ·  All backup/cleanup operations run a dry-run preview first and order sessions oldest first.",
            state.archive_dir.display()
        )
        .as_str(),
    );
    p.set_css("font-size: 11px; color: #666158; margin: 0;");
    dir_note.add_child(p);
    view.add_child(dir_note);
    view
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

fn render_parsed_session_dom(
    preview: &ParsedSessionPreview,
    image_cache: &[Option<ImageRef>],
) -> Dom {
    let mut container = Dom::create_div();
    container.set_css("display: flex; flex-direction: column; gap: 8px;");
    let mut img_cursor = 0usize;

    for block in &preview.blocks {
        match block {
            ParsedSessionBlock::Turn { role, markdown } => {
                let is_user = role.eq_ignore_ascii_case("user");
                let accent = if is_user { "#b85020" } else { "#2c6b3f" };
                let bg = if is_user { "#f7efe6" } else { "#f4f2ec" };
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
                    "background-color: #f0ede6; border-left: 2px solid #9e978b; \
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
                    "font-size: 11px; font-style: italic; color: #635e54; margin: 0; line-height: 1.4;",
                );
                card.add_child(lbl);
                container.add_child(card);
            }
            ParsedSessionBlock::ToolCall { name, summary } => {
                let mut row = Dom::create_div();
                row.set_css(
                    "background-color: #eef2ea; border: 1px solid #cbd6c2; \
                     border-radius: 5px; padding: 6px 10px;",
                );
                let mut p = Dom::create_p_with_text(format!("● {name}({summary})").as_str());
                p.set_css(
                    "font-family: monospace; font-size: 11px; color: #265934; margin: 0; \
                     line-height: 1.35;",
                );
                row.add_child(p);
                container.add_child(row);
            }
            ParsedSessionBlock::ToolResult { output, is_error } => {
                let border = if *is_error { "#c97a7a" } else { "#d4cec0" };
                let fg = if *is_error { "#8c2323" } else { "#444038" };
                let mut box_div = Dom::create_div();
                box_div.set_css(
                    format!(
                        "background-color: #f3f0e8; border: 1px solid {border}; \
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
                bytes: _,
                size_bytes,
            } => {
                let mut img_card = Dom::create_div();
                img_card.set_css(
                    "background-color: #f4f1ea; border: 1px solid #d4cec0; \
                     border-radius: 6px; padding: 8px; display: flex; flex-direction: column; gap: 4px;",
                );
                let mut caption = Dom::create_p_with_text(
                    format!(
                        "Image · {media_type} · {}",
                        format_bytes(*size_bytes as u64)
                    )
                    .as_str(),
                );
                caption.set_css("font-size: 10px; color: #5c574d; margin: 0;");
                img_card.add_child(caption);
                let decoded = image_cache.get(img_cursor).and_then(Clone::clone);
                img_cursor += 1;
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
                    "font-family: monospace; font-size: 11px; color: #5c574d; \
                     padding: 6px 10px; background-color: #f0ede5; border-radius: 4px; margin: 0;",
                );
                container.add_child(ph);
            }
            ParsedSessionBlock::Note(n) => {
                let mut p = Dom::create_p_with_text(n.as_str());
                p.set_css(
                    "font-size: 11px; color: #5c574d; margin: 0; white-space: pre-wrap; line-height: 1.4;",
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
        note.set_css("font-size: 11px; font-style: italic; color: #6e685d; margin: 6px 0 0 0;");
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
            "background-color: #f0ede5; border: 1px solid #d4cec0; border-radius: 6px; \
             padding: 8px 10px; margin: 3px 0;",
        );
        let mut pre = Dom::create_p_with_text(buf.join("\n").as_str());
        pre.set_css(
            "font-family: monospace; font-size: 11px; color: #2b2924; margin: 0; \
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
            hr.set_css("height: 1px; background-color: #d4cec0; margin: 6px 0;");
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
                    "font-size: {size}; font-weight: bold; color: #244b2c; \
                     margin: 6px 0 2px 0; line-height: 1.35;"
                )
                .as_str(),
            );
            container.add_child(h);
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            let mut bq = Dom::create_p_with_text(q);
            bq.set_css(
                "font-size: 12px; font-style: italic; color: #5c574d; \
                 border-left: 2px solid #9e978b; padding-left: 10px; margin: 2px 0; line-height: 1.45;",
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
                "font-size: 12px; line-height: 1.5; color: #262420; margin: 0 0 2px 12px;",
            );
            container.add_child(li);
        } else if !trimmed.is_empty() {
            let p = render_inline_md_row(
                "",
                raw,
                "font-size: 12px; line-height: 1.5; color: #262420; margin: 0 0 3px 0;",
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
        bullet.set_css("color: #2c6b3f; font-weight: bold; margin-right: 4px;");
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
                "font-family: monospace; font-size: 11px; color: #244b2c; \
                 background-color: #e9e4d8; padding: 0 3px; border-radius: 3px;",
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
            span.set_css("font-weight: bold; color: #1b1916;");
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
            span.set_css("font-style: italic; color: #3a362e;");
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

/// Renders HTML to A4 PDF bytes using Azul's already-linked HTML parser and PDF engine.
///
/// Returns an error if the linked Azul build was compiled without the `pdf` feature
/// (in which case `dom_to_pdf` returns an empty buffer).
pub fn html_to_pdf_bytes(html: &str) -> Result<Vec<u8>, String> {
    const A4_WIDTH_PX: f32 = 793.7;
    const A4_HEIGHT_PX: f32 = 1122.5;
    let xml = azul::desktop::xml::parse_html(html);
    let dom = azul::desktop::xml::dom_from_parsed_xml(xml);
    let pdf = azul::desktop::extra::pdf::dom_to_pdf(dom, A4_WIDTH_PX, A4_HEIGHT_PX);
    let bytes = pdf.as_slice();
    if bytes.is_empty() {
        return Err(
            "HTML -> PDF export requires rebuilding kraut-gui with Azul's `pdf` feature enabled"
                .to_string(),
        );
    }
    Ok(bytes.to_vec())
}

pub fn run_gui() {
    let mut config = AppConfig::create().with_theme("flora");
    config.add_font("Calmet UI", CALMET_REGULAR.to_vec());
    config.add_font("Calmet UI", CALMET_ITALIC.to_vec());
    config.set_theme_font(azul::str::String::from(CALMET_STACK));

    let app = App::create(RefAny::new(AppState::empty()), config);
    let mut window = WindowCreateOptions::create(layout);
    window.window_state.title = "Kraut Code — Workspace & Chat".into();
    window.window_state.size.dimensions = LogicalSize::create(1240.0, 760.0);
    // Start background scanning off the main thread right after the window opens.
    window.create_callback = Some(Callback::create(on_window_created)).into();
    // Disable native OS titlebar — app draws Azul's Titlebar widget.
    window.window_state.flags.decorations = WindowDecorations::NoTitle;
    // Explicitly disable GPU acceleration — pure CPU software rendering via azul cpurender.
    window.window_state.renderer_options.hw_accel = HwAcceleration::Disabled;
    app.run(window);
}
