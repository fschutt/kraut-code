//! Kraut Code remote-control extension over `azlin-review-link` (`../azul/libs/review-link`).
//!
//! Directly reuses `azlin-review-link` and `azlin-appkit::qr` for:
//! - Frame constants (`MAGIC = 0xA7`, `WIRE_VERSION = 1`, `MAX_FRAME_BYTES`, `PAIRING_SECRET_BYTES`)
//! - Pairing offers (`azrv2:...`), OS entropy (`OsEntropy`), HMAC-SHA256 proofs (`proof`,
//!   `verify_proof`), and 6-digit SAS confirmation codes (`confirmation_code`, `format_code`)
//! - Scannable QR code generation (`azul_appkit::qr::QrCode`, ISO/IEC 18004 level M, zero copies)
//! - Identity & pairing persistence (`FileStore`, `MemoryStore`, `PhoneStore`, `load_identity`)
//! - Local-network iroh transport (`iroh_link::IrohLink`, enabled in `kraut-gui` via feature `azul`)
//!
//! Tags `1..=26` belong to `azlin-review-link`; Kraut Code adds only its session/prompt/approval
//! extension frames on tags `27..=34`.

pub use azul_appkit::qr::{MAX_BYTES as QR_MAX_BYTES, QrCode, QrError};
pub use azul_review_link::limits::{
    ALPN as AZREVIEW_ALPN, MAGIC, MAX_FRAME_BYTES, PAIRING_SECRET_BYTES,
};
pub use azul_review_link::link::{Delivery, Link, LinkEvent, Millis, PeerHandle};
pub use azul_review_link::pairing::{
    Entropy, EntropyError, OFFER_PREFIX, OfferError, OsEntropy, PairingOffer, confirmation_code,
    format_code, is_valid_ticket, new_secret, proof, verify_proof,
};
pub use azul_review_link::store::{FileStore, MemoryStore, PhoneStore, load_identity};
pub use azul_review_link::wire::{DecodeError, WIRE_VERSION};

/// Kraut Code's own iroh ALPN (distinct from `azreview/companion/1`).
pub const KRAUT_ALPN: &str = "kraut/companion/1";

/// Back-compat alias pointing to Kraut's custom ALPN.
pub const ALPN: &str = KRAUT_ALPN;

/// Which iroh relay server an endpoint uses (`default` = n0 public relay, testing only).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RelaySpec {
    /// Direct LAN / IP paths only (recommended default for local desk pairing).
    #[default]
    Disabled,
    /// Public n0 relay servers (convenient for testing only; do not rely on for production).
    DefaultN0,
    /// Self-hosted or operator-chosen relay URL (`https://...`).
    Custom(String),
}

/// Azlin's own iroh relay address (matches `azlin-appkit-config::azlin_config::AZLIN_RELAY`).
pub const AZLIN_RELAY_URL: &str = "https://connect.azlin.io";

impl RelaySpec {
    /// Parses `off|disabled|lan|none|0`, `default|n0|1`, `azlin`, or a custom `http(s)://` relay URL.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.is_empty()
            || s == "0"
            || s.eq_ignore_ascii_case("off")
            || s.eq_ignore_ascii_case("disabled")
            || s.eq_ignore_ascii_case("lan")
            || s.eq_ignore_ascii_case("none")
        {
            return Ok(Self::Disabled);
        }
        if s == "1" || s.eq_ignore_ascii_case("default") || s.eq_ignore_ascii_case("n0") {
            return Ok(Self::DefaultN0);
        }
        if s.eq_ignore_ascii_case("azlin") {
            return Ok(Self::Custom(AZLIN_RELAY_URL.to_string()));
        }
        if s.starts_with("https://") || s.starts_with("http://") {
            return Ok(Self::Custom(s.to_string()));
        }
        Err(format!(
            "invalid relay '{s}': expected 'off', 'default', 'azlin', or an https:// relay URL"
        ))
    }

    /// Reads `KRAUT_IROH_RELAY`, falling back to `AZMEET_RELAY`, then `~/.azlin/config.json`
    /// (`endpoints.relay`), and finally [`RelaySpec::Disabled`] when unset.
    pub fn from_env() -> Self {
        if let Ok(v) = std::env::var("KRAUT_IROH_RELAY").or_else(|_| std::env::var("AZMEET_RELAY"))
            && let Ok(spec) = Self::parse(&v)
        {
            return spec;
        }
        if let Some(v) = read_azlin_config_relay()
            && let Ok(spec) = Self::parse(&v)
        {
            return spec;
        }
        Self::Disabled
    }

    /// Human-readable label for CLI/TUI/GUI status displays.
    pub fn label(&self) -> String {
        match self {
            Self::Disabled => "disabled (direct LAN only)".into(),
            Self::DefaultN0 => "default (n0 public relay — testing only)".into(),
            Self::Custom(url) => format!("custom ({url})"),
        }
    }
}

/// High-level event produced by [`CompanionHostState::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionHostEvent {
    PeerConnected {
        peer: PeerHandle,
        id: String,
    },
    PeerDisconnected {
        peer: PeerHandle,
        reason: String,
    },
    PromptSubmitted {
        peer: PeerHandle,
        session_id: String,
        prompt: String,
    },
    VoiceText {
        peer: PeerHandle,
        session_id: String,
        text: String,
    },
    PermissionDecision {
        peer: PeerHandle,
        request_id: String,
        allow: bool,
        always: bool,
    },
    Interrupted {
        peer: PeerHandle,
        session_id: String,
    },
    ProtocolError {
        peer: PeerHandle,
        error: DecodeError,
    },
    LinkFailed {
        text: String,
    },
}

/// Pure-Rust host state machine wired over any `azlin-review-link` [`Link`] transport.
#[derive(Debug, Default)]
pub struct CompanionHostState {
    pub peers: Vec<PeerHandle>,
    pub sessions: Vec<RemoteSessionSummary>,
}

impl CompanionHostState {
    pub fn new(sessions: Vec<RemoteSessionSummary>) -> Self {
        Self {
            peers: Vec::new(),
            sessions,
        }
    }

    /// Replaces the advertised session list.
    pub fn set_sessions(&mut self, sessions: Vec<RemoteSessionSummary>) {
        self.sessions = sessions;
    }

    /// Polls `link`, answers `ListSessions` automatically, and emits [`CompanionHostEvent`]s.
    pub fn poll<L: Link>(&mut self, link: &mut L, now_ms: Millis) -> Vec<CompanionHostEvent> {
        let mut out = Vec::new();
        for ev in link.poll(now_ms) {
            match ev {
                LinkEvent::Connected { peer, id } => {
                    if !self.peers.contains(&peer) {
                        self.peers.push(peer);
                    }
                    if let Ok(bytes) = encode_frame(&CompanionFrame::SessionList {
                        sessions: self.sessions.clone(),
                    }) {
                        let _ = link.send(now_ms, peer, &bytes, Delivery::Reliable);
                    }
                    out.push(CompanionHostEvent::PeerConnected { peer, id });
                }
                LinkEvent::Disconnected { peer, reason } => {
                    self.peers.retain(|&p| p != peer);
                    out.push(CompanionHostEvent::PeerDisconnected { peer, reason });
                }
                LinkEvent::Received { peer, bytes, .. } => match decode_frame(&bytes) {
                    Ok(CompanionFrame::ListSessions) => {
                        if let Ok(resp) = encode_frame(&CompanionFrame::SessionList {
                            sessions: self.sessions.clone(),
                        }) {
                            let _ = link.send(now_ms, peer, &resp, Delivery::Reliable);
                        }
                    }
                    Ok(CompanionFrame::SubmitPrompt { session_id, prompt }) => {
                        out.push(CompanionHostEvent::PromptSubmitted {
                            peer,
                            session_id,
                            prompt,
                        });
                    }
                    Ok(CompanionFrame::VoiceText { session_id, text }) => {
                        out.push(CompanionHostEvent::VoiceText {
                            peer,
                            session_id,
                            text,
                        });
                    }
                    Ok(CompanionFrame::PermissionDecision {
                        request_id,
                        allow,
                        always,
                    }) => {
                        out.push(CompanionHostEvent::PermissionDecision {
                            peer,
                            request_id,
                            allow,
                            always,
                        });
                    }
                    Ok(CompanionFrame::Interrupted { session_id }) => {
                        out.push(CompanionHostEvent::Interrupted { peer, session_id });
                    }
                    Ok(_) => {}
                    Err(error) => {
                        out.push(CompanionHostEvent::ProtocolError { peer, error });
                    }
                },
                LinkEvent::Failed { text } => {
                    out.push(CompanionHostEvent::LinkFailed { text });
                }
                LinkEvent::Ready { .. } => {}
            }
        }
        out
    }

    /// Broadcasts a streaming transcript delta to all connected peers.
    pub fn broadcast_delta<L: Link>(
        &self,
        link: &mut L,
        now_ms: Millis,
        session_id: &str,
        text: &str,
        done: bool,
    ) {
        let Ok(bytes) = encode_frame(&CompanionFrame::TranscriptDelta {
            session_id: session_id.to_string(),
            text: text.to_string(),
            done,
        }) else {
            return;
        };
        for &peer in &self.peers {
            let _ = link.send(now_ms, peer, &bytes, Delivery::Reliable);
        }
    }

    /// Broadcasts a permission prompt request to all connected peers.
    pub fn broadcast_permission_request<L: Link>(
        &self,
        link: &mut L,
        now_ms: Millis,
        request_id: &str,
        tool_name: &str,
        summary: &str,
    ) {
        let Ok(bytes) = encode_frame(&CompanionFrame::PermissionRequest {
            request_id: request_id.to_string(),
            tool_name: tool_name.to_string(),
            summary: summary.to_string(),
        }) else {
            return;
        };
        for &peer in &self.peers {
            let _ = link.send(now_ms, peer, &bytes, Delivery::Reliable);
        }
    }
}

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Maximum sessions carried in a single `SessionList` frame.
pub const MAX_SESSIONS: usize = 128;
/// Maximum bytes in a prompt or transcript delta payload.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Maximum bytes in a host/device name.
pub const MAX_NAME_BYTES: usize = 96;
/// Maximum bytes in a session/request ID.
pub const MAX_ID_BYTES: usize = 96;

/// Kraut extension frame tags (`1..=26` are reserved for `azlin-review-link`).
pub mod tag {
    pub const LIST_SESSIONS: u8 = 27;
    pub const SESSION_LIST: u8 = 28;
    pub const SUBMIT_PROMPT: u8 = 29;
    pub const TRANSCRIPT_DELTA: u8 = 30;
    pub const PERMISSION_REQUEST: u8 = 31;
    pub const PERMISSION_DECISION: u8 = 32;
    pub const INTERRUPTED: u8 = 33;
    pub const VOICE_TEXT: u8 = 34;
}

/// Summary of one local session sent over the companion link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSessionSummary {
    pub id: String,
    pub title: String,
    pub model: String,
    pub active: bool,
}

/// Kraut Companion extension frames (tags `27..=34`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanionFrame {
    ListSessions,
    SessionList {
        sessions: Vec<RemoteSessionSummary>,
    },
    SubmitPrompt {
        session_id: String,
        prompt: String,
    },
    TranscriptDelta {
        session_id: String,
        text: String,
        done: bool,
    },
    PermissionRequest {
        request_id: String,
        tool_name: String,
        summary: String,
    },
    PermissionDecision {
        request_id: String,
        allow: bool,
        always: bool,
    },
    Interrupted {
        session_id: String,
    },
    VoiceText {
        session_id: String,
        text: String,
    },
}

fn put_str(buf: &mut Vec<u8>, s: &str, max: usize, field: &'static str) -> Result<(), DecodeError> {
    if s.len() > max {
        return Err(DecodeError::TooLong {
            field,
            len: s.len(),
            max,
        });
    }
    let len = u16::try_from(s.len()).map_err(|_| DecodeError::TooLong {
        field,
        len: s.len(),
        max: u16::MAX as usize,
    })?;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

fn take_u8<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<u8, DecodeError> {
    let (&b, rest) = cur.split_first().ok_or(DecodeError::Truncated { field })?;
    *cur = rest;
    Ok(b)
}

fn take_bool<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<bool, DecodeError> {
    match take_u8(cur, field)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(DecodeError::BadValue { field }),
    }
}

fn take_u16<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<u16, DecodeError> {
    if cur.len() < 2 {
        return Err(DecodeError::Truncated { field });
    }
    let (head, rest) = cur.split_at(2);
    *cur = rest;
    Ok(u16::from_le_bytes([head[0], head[1]]))
}

fn take_str<'a>(
    cur: &mut &'a [u8],
    max: usize,
    field: &'static str,
) -> Result<String, DecodeError> {
    let len = take_u16(cur, field)? as usize;
    if len > max {
        return Err(DecodeError::TooLong { field, len, max });
    }
    if cur.len() < len {
        return Err(DecodeError::Truncated { field });
    }
    let (bytes, rest) = cur.split_at(len);
    *cur = rest;
    std::str::from_utf8(bytes)
        .map(str::to_string)
        .map_err(|_| DecodeError::BadUtf8 { field })
}

/// Encodes a [`CompanionFrame`] using `azlin-review-link`'s frame header (`MAGIC`, `WIRE_VERSION`).
pub fn encode_frame(frame: &CompanionFrame) -> Result<Vec<u8>, DecodeError> {
    let mut buf = Vec::with_capacity(64);
    buf.push(MAGIC);
    buf.push(WIRE_VERSION);
    match frame {
        CompanionFrame::ListSessions => buf.push(tag::LIST_SESSIONS),
        CompanionFrame::SessionList { sessions } => {
            buf.push(tag::SESSION_LIST);
            if sessions.len() > MAX_SESSIONS {
                return Err(DecodeError::TooLong {
                    field: "sessions",
                    len: sessions.len(),
                    max: MAX_SESSIONS,
                });
            }
            let count = u16::try_from(sessions.len()).map_err(|_| DecodeError::TooLong {
                field: "sessions",
                len: sessions.len(),
                max: MAX_SESSIONS,
            })?;
            buf.extend_from_slice(&count.to_le_bytes());
            for s in sessions {
                put_str(&mut buf, &s.id, MAX_ID_BYTES, "session.id")?;
                put_str(&mut buf, &s.title, MAX_NAME_BYTES * 2, "session.title")?;
                put_str(&mut buf, &s.model, MAX_NAME_BYTES, "session.model")?;
                buf.push(u8::from(s.active));
            }
        }
        CompanionFrame::SubmitPrompt { session_id, prompt } => {
            buf.push(tag::SUBMIT_PROMPT);
            put_str(&mut buf, session_id, MAX_ID_BYTES, "session_id")?;
            put_str(&mut buf, prompt, MAX_TEXT_BYTES, "prompt")?;
        }
        CompanionFrame::TranscriptDelta {
            session_id,
            text,
            done,
        } => {
            buf.push(tag::TRANSCRIPT_DELTA);
            put_str(&mut buf, session_id, MAX_ID_BYTES, "session_id")?;
            put_str(&mut buf, text, MAX_TEXT_BYTES, "text")?;
            buf.push(u8::from(*done));
        }
        CompanionFrame::PermissionRequest {
            request_id,
            tool_name,
            summary,
        } => {
            buf.push(tag::PERMISSION_REQUEST);
            put_str(&mut buf, request_id, MAX_ID_BYTES, "request_id")?;
            put_str(&mut buf, tool_name, MAX_NAME_BYTES, "tool_name")?;
            put_str(&mut buf, summary, 2048, "summary")?;
        }
        CompanionFrame::PermissionDecision {
            request_id,
            allow,
            always,
        } => {
            buf.push(tag::PERMISSION_DECISION);
            put_str(&mut buf, request_id, MAX_ID_BYTES, "request_id")?;
            buf.push(u8::from(*allow));
            buf.push(u8::from(*always));
        }
        CompanionFrame::Interrupted { session_id } => {
            buf.push(tag::INTERRUPTED);
            put_str(&mut buf, session_id, MAX_ID_BYTES, "session_id")?;
        }
        CompanionFrame::VoiceText { session_id, text } => {
            buf.push(tag::VOICE_TEXT);
            put_str(&mut buf, session_id, MAX_ID_BYTES, "session_id")?;
            put_str(&mut buf, text, MAX_TEXT_BYTES, "text")?;
        }
    }
    if buf.len() > MAX_FRAME_BYTES {
        return Err(DecodeError::TooLarge {
            len: buf.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    Ok(buf)
}

/// Decodes a Kraut extension frame without panicking on any input byte sequence.
pub fn decode_frame(bytes: &[u8]) -> Result<CompanionFrame, DecodeError> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(DecodeError::TooLarge {
            len: bytes.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let mut cur = bytes;
    let magic = take_u8(&mut cur, "magic")?;
    if magic != MAGIC {
        return Err(DecodeError::BadMagic);
    }
    let version = take_u8(&mut cur, "version")?;
    if version != WIRE_VERSION {
        return Err(DecodeError::UnsupportedVersion {
            got: version,
            ours: WIRE_VERSION,
        });
    }
    let t = take_u8(&mut cur, "tag")?;
    let frame = match t {
        tag::LIST_SESSIONS => CompanionFrame::ListSessions,
        tag::SESSION_LIST => {
            let count = take_u16(&mut cur, "sessions.count")? as usize;
            if count > MAX_SESSIONS {
                return Err(DecodeError::TooLong {
                    field: "sessions",
                    len: count,
                    max: MAX_SESSIONS,
                });
            }
            let mut sessions = Vec::with_capacity(count.min(16));
            for _ in 0..count {
                let id = take_str(&mut cur, MAX_ID_BYTES, "session.id")?;
                let title = take_str(&mut cur, MAX_NAME_BYTES * 2, "session.title")?;
                let model = take_str(&mut cur, MAX_NAME_BYTES, "session.model")?;
                let active = take_bool(&mut cur, "session.active")?;
                sessions.push(RemoteSessionSummary {
                    id,
                    title,
                    model,
                    active,
                });
            }
            CompanionFrame::SessionList { sessions }
        }
        tag::SUBMIT_PROMPT => CompanionFrame::SubmitPrompt {
            session_id: take_str(&mut cur, MAX_ID_BYTES, "session_id")?,
            prompt: take_str(&mut cur, MAX_TEXT_BYTES, "prompt")?,
        },
        tag::TRANSCRIPT_DELTA => CompanionFrame::TranscriptDelta {
            session_id: take_str(&mut cur, MAX_ID_BYTES, "session_id")?,
            text: take_str(&mut cur, MAX_TEXT_BYTES, "text")?,
            done: take_bool(&mut cur, "done")?,
        },
        tag::PERMISSION_REQUEST => CompanionFrame::PermissionRequest {
            request_id: take_str(&mut cur, MAX_ID_BYTES, "request_id")?,
            tool_name: take_str(&mut cur, MAX_NAME_BYTES, "tool_name")?,
            summary: take_str(&mut cur, 2048, "summary")?,
        },
        tag::PERMISSION_DECISION => CompanionFrame::PermissionDecision {
            request_id: take_str(&mut cur, MAX_ID_BYTES, "request_id")?,
            allow: take_bool(&mut cur, "allow")?,
            always: take_bool(&mut cur, "always")?,
        },
        tag::INTERRUPTED => CompanionFrame::Interrupted {
            session_id: take_str(&mut cur, MAX_ID_BYTES, "session_id")?,
        },
        tag::VOICE_TEXT => CompanionFrame::VoiceText {
            session_id: take_str(&mut cur, MAX_ID_BYTES, "session_id")?,
            text: take_str(&mut cur, MAX_TEXT_BYTES, "text")?,
        },
        other => return Err(DecodeError::UnknownTag(other)),
    };
    if !cur.is_empty() {
        return Err(DecodeError::Trailing { extra: cur.len() });
    }
    Ok(frame)
}

/// Creates a fresh `azlin-review-link` pairing offer for `ticket` using OS entropy.
pub fn generate_pairing_offer(ticket: impl Into<String>) -> Result<PairingOffer, String> {
    let secret = new_secret(&mut OsEntropy).map_err(|e| format!("OS entropy failed: {e}"))?;
    Ok(PairingOffer {
        ticket: ticket.into(),
        secret,
    })
}

/// Default path for the companion pairing offer (`~/.kraut/companion-offer.txt`).
pub fn companion_state_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kraut")
        .join("companion-offer.txt")
}

fn read_azlin_config_relay() -> Option<String> {
    let path = dirs::home_dir()?.join(".azlin").join("config.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("endpoints")?
        .get("relay")?
        .as_str()
        .map(str::to_string)
}

/// Saves the `azrv2:...` pairing offer text to `path`.
pub fn save_pairing_offer(offer: &PairingOffer, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    std::fs::write(path, offer.to_text())
        .map_err(|e| format!("write {} failed: {e}", path.display()))
}

/// Renders an `azlin-appkit` [`QrCode`] as compact Unicode half-block rows for terminal/TUI display.
/// Uses a 2-module light quiet zone on every side (dark = `black`, light = `white` so scanners
/// read dark modules on a bright background in dark terminals).
pub fn render_qr_half_blocks(qr: &QrCode) -> Vec<String> {
    let size = qr.size();
    let quiet: usize = 2;
    let total = size + quiet * 2;
    let is_light = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= quiet + size || y >= quiet + size {
            true
        } else {
            !qr.is_dark(x - quiet, y - quiet)
        }
    };
    let mut rows = Vec::with_capacity(total.div_ceil(2));
    let mut y = 0;
    while y < total {
        let mut line = String::with_capacity(total * 3);
        for x in 0..total {
            let top_light = is_light(x, y);
            let bot_light = if y + 1 < total {
                is_light(x, y + 1)
            } else {
                true
            };
            let ch = match (top_light, bot_light) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            line.push(ch);
        }
        rows.push(line);
        y += 2;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_and_malformed_inputs_never_panic() {
        let frames = vec![
            CompanionFrame::ListSessions,
            CompanionFrame::SessionList {
                sessions: vec![RemoteSessionSummary {
                    id: "s1".into(),
                    title: "Fix tests".into(),
                    model: "claude-haiku-4-5".into(),
                    active: true,
                }],
            },
            CompanionFrame::SubmitPrompt {
                session_id: "s1".into(),
                prompt: "Run clippy".into(),
            },
            CompanionFrame::TranscriptDelta {
                session_id: "s1".into(),
                text: "All green!".into(),
                done: true,
            },
            CompanionFrame::PermissionRequest {
                request_id: "r1".into(),
                tool_name: "Bash".into(),
                summary: "cargo test".into(),
            },
            CompanionFrame::PermissionDecision {
                request_id: "r1".into(),
                allow: true,
                always: false,
            },
            CompanionFrame::Interrupted {
                session_id: "s1".into(),
            },
            CompanionFrame::VoiceText {
                session_id: "s1".into(),
                text: "summarize diff".into(),
            },
        ];

        for frame in frames {
            let enc = encode_frame(&frame).expect("encode");
            assert_eq!(enc[0], MAGIC);
            assert_eq!(enc[1], WIRE_VERSION);
            let dec = decode_frame(&enc).expect("decode");
            assert_eq!(dec, frame);
        }

        assert_eq!(
            decode_frame(&[]),
            Err(DecodeError::Truncated { field: "magic" })
        );
        assert_eq!(decode_frame(&[0x00, 1, 27]), Err(DecodeError::BadMagic));
        assert_eq!(
            decode_frame(&[MAGIC, 9, 27]),
            Err(DecodeError::UnsupportedVersion { got: 9, ours: 1 })
        );
        assert_eq!(
            decode_frame(&[MAGIC, 1, 99]),
            Err(DecodeError::UnknownTag(99))
        );
        assert_eq!(
            decode_frame(&[MAGIC, 1, tag::LIST_SESSIONS, 0xFF]),
            Err(DecodeError::Trailing { extra: 1 })
        );
    }

    #[test]
    fn reused_azlin_review_link_pairing_offer_and_proof_roundtrip() {
        let offer = generate_pairing_offer("node12345").expect("offer");
        let text = offer.to_text();
        assert!(text.starts_with("azrv2:"));
        let parsed = PairingOffer::parse(&text).expect("parse offer");
        assert_eq!(parsed, offer);

        let code = format_code(confirmation_code(&offer.secret, "host-a", "phone-b"));
        assert_eq!(code.len(), 7); // "NNN NNN"
        let p = proof(&offer.secret, "host-a", "phone-b");
        assert!(verify_proof(&offer.secret, "host-a", "phone-b", &p));
        assert!(!verify_proof(&offer.secret, "host-a", "phone-other", &p));

        let qr = QrCode::encode(text.as_bytes()).expect("qr encode");
        let lines = render_qr_half_blocks(&qr);
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|l| l.chars().count() == qr.size() + 4));
    }

    #[test]
    fn relay_spec_parses_disabled_default_and_custom_urls() {
        assert_eq!(RelaySpec::parse("off").unwrap(), RelaySpec::Disabled);
        assert_eq!(RelaySpec::parse("disabled").unwrap(), RelaySpec::Disabled);
        assert_eq!(RelaySpec::parse("lan").unwrap(), RelaySpec::Disabled);
        assert_eq!(RelaySpec::parse("default").unwrap(), RelaySpec::DefaultN0);
        assert_eq!(RelaySpec::parse("n0").unwrap(), RelaySpec::DefaultN0);
        assert_eq!(
            RelaySpec::parse("azlin").unwrap(),
            RelaySpec::Custom(AZLIN_RELAY_URL.into())
        );
        assert_eq!(
            RelaySpec::parse("https://relay.krautcode.app").unwrap(),
            RelaySpec::Custom("https://relay.krautcode.app".into())
        );
        assert!(RelaySpec::parse("ftp://invalid").is_err());
    }

    #[test]
    fn host_state_dispatches_frames_over_azlin_review_link_mock_net() {
        let net = azul_review_link::mock::MockNet::new();
        let mut host_link = net.endpoint("host");
        let mut phone_link = net.endpoint("phone");
        let host_ticket = host_link.ticket();
        phone_link.connect(10, &host_ticket).expect("connect");

        let mut host = CompanionHostState::new(vec![RemoteSessionSummary {
            id: "sess-1".into(),
            title: "Refactor auth".into(),
            model: "claude-haiku-4-5".into(),
            active: true,
        }]);

        let host_evs = host.poll(&mut host_link, 50);
        assert!(
            host_evs
                .iter()
                .any(|e| matches!(e, CompanionHostEvent::PeerConnected { .. }))
        );
        assert_eq!(host.peers.len(), 1);

        // Phone receives the automatic SessionList pushed on connect.
        let phone_evs = phone_link.poll(100);
        let got_list = phone_evs.iter().find_map(|ev| match ev {
            LinkEvent::Received { bytes, .. } => decode_frame(bytes).ok(),
            _ => None,
        });
        assert!(matches!(
            got_list,
            Some(CompanionFrame::SessionList { sessions }) if sessions.len() == 1 && sessions[0].id == "sess-1"
        ));

        // Phone sends VoiceText + PermissionDecision to host.
        let peer = phone_evs
            .iter()
            .find_map(|ev| match ev {
                LinkEvent::Connected { peer, .. } => Some(*peer),
                _ => None,
            })
            .expect("phone connected");
        let voice = encode_frame(&CompanionFrame::VoiceText {
            session_id: "sess-1".into(),
            text: "run unit tests".into(),
        })
        .expect("encode voice");
        assert!(phone_link.send(110, peer, &voice, Delivery::Reliable));
        let perm = encode_frame(&CompanionFrame::PermissionDecision {
            request_id: "req-1".into(),
            allow: true,
            always: false,
        })
        .expect("encode perm");
        assert!(phone_link.send(111, peer, &perm, Delivery::Reliable));

        let dispatched = host.poll(&mut host_link, 200);
        assert!(dispatched.iter().any(|e| matches!(
            e,
            CompanionHostEvent::VoiceText { session_id, text, .. }
                if session_id == "sess-1" && text == "run unit tests"
        )));
        assert!(dispatched.iter().any(|e| matches!(
            e,
            CompanionHostEvent::PermissionDecision { request_id, allow: true, always: false, .. }
                if request_id == "req-1"
        )));
    }
}
