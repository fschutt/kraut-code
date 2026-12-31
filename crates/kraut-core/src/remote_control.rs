//! Azlin Companion-compatible LAN pairing and binary frame codec for `kraut remote-control`.
//!
//! Shares the exact frame header and safety posture of `../azul/libs/review-link`:
//! `[MAGIC = 0xA7][WIRE_VERSION = 1][tag][payload]` with little-endian lengths checked against
//! hard caps BEFORE allocation, total decoding (no panics on arbitrary peer bytes), and no
//! relay binding by default.
//!
//! Tags `1..=26` stay reserved for `azlin-review-link` (`azreview/companion/1`); Kraut Code
//! remote-control frames use extension tags `27..=34`.

use azul_crypto::Rng;
use azul_crypto::rng::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// First byte of every frame (matches `azlin-review-link::limits::MAGIC`).
pub const MAGIC: u8 = 0xA7;
/// Wire format version (matches `azlin-review-link::wire::WIRE_VERSION`).
pub const WIRE_VERSION: u8 = 1;
/// Application protocol name for local-network iroh endpoints.
pub const ALPN: &str = "kraut/companion/1";
/// Hard cap on any encoded frame (256 KiB).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
/// One-time pairing secret size (256 bits).
pub const PAIRING_SECRET_BYTES: usize = 32;
/// Maximum sessions carried in a single `SessionList` frame.
pub const MAX_SESSIONS: usize = 128;
/// Maximum bytes in a prompt or transcript delta payload.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Maximum bytes in a host/device name.
pub const MAX_NAME_BYTES: usize = 96;
/// Maximum bytes in a session/request ID.
pub const MAX_ID_BYTES: usize = 96;

/// Extension frame tags (`1..=26` are reserved for `azlin-review-link`).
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

/// Error returned when encoding or decoding a companion frame fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    TooLarge {
        len: usize,
        max: usize,
    },
    BadMagic,
    UnsupportedVersion {
        got: u8,
        ours: u8,
    },
    UnknownTag(u8),
    Truncated {
        field: &'static str,
    },
    TooLong {
        field: &'static str,
        len: usize,
        max: usize,
    },
    BadUtf8 {
        field: &'static str,
    },
    BadValue {
        field: &'static str,
    },
    Trailing {
        extra: usize,
    },
}

impl core::fmt::Display for FrameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooLarge { len, max } => write!(f, "frame {len} bytes exceeds cap {max}"),
            Self::BadMagic => f.write_str("bad frame magic (expected 0xA7)"),
            Self::UnsupportedVersion { got, ours } => {
                write!(f, "unsupported wire version {got} (expected {ours})")
            }
            Self::UnknownTag(t) => write!(f, "unknown companion frame tag {t}"),
            Self::Truncated { field } => write!(f, "frame truncated inside {field}"),
            Self::TooLong { field, len, max } => {
                write!(f, "{field} length {len} exceeds cap {max}")
            }
            Self::BadUtf8 { field } => write!(f, "{field} is not valid UTF-8"),
            Self::BadValue { field } => write!(f, "{field} has an invalid value"),
            Self::Trailing { extra } => write!(f, "{extra} trailing bytes after frame"),
        }
    }
}

impl std::error::Error for FrameError {}

fn put_str(buf: &mut Vec<u8>, s: &str, max: usize, field: &'static str) -> Result<(), FrameError> {
    if s.len() > max {
        return Err(FrameError::TooLong {
            field,
            len: s.len(),
            max,
        });
    }
    let len = u16::try_from(s.len()).map_err(|_| FrameError::TooLong {
        field,
        len: s.len(),
        max: u16::MAX as usize,
    })?;
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    Ok(())
}

fn take_u8<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<u8, FrameError> {
    let (&b, rest) = cur.split_first().ok_or(FrameError::Truncated { field })?;
    *cur = rest;
    Ok(b)
}

fn take_bool<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<bool, FrameError> {
    match take_u8(cur, field)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FrameError::BadValue { field }),
    }
}

fn take_u16<'a>(cur: &mut &'a [u8], field: &'static str) -> Result<u16, FrameError> {
    if cur.len() < 2 {
        return Err(FrameError::Truncated { field });
    }
    let (head, rest) = cur.split_at(2);
    *cur = rest;
    Ok(u16::from_le_bytes([head[0], head[1]]))
}

fn take_str<'a>(cur: &mut &'a [u8], max: usize, field: &'static str) -> Result<String, FrameError> {
    let len = take_u16(cur, field)? as usize;
    if len > max {
        return Err(FrameError::TooLong { field, len, max });
    }
    if cur.len() < len {
        return Err(FrameError::Truncated { field });
    }
    let (bytes, rest) = cur.split_at(len);
    *cur = rest;
    std::str::from_utf8(bytes)
        .map(str::to_string)
        .map_err(|_| FrameError::BadUtf8 { field })
}

/// Encodes a [`CompanionFrame`] into a bounded binary frame.
pub fn encode_frame(frame: &CompanionFrame) -> Result<Vec<u8>, FrameError> {
    let mut buf = Vec::with_capacity(64);
    buf.push(MAGIC);
    buf.push(WIRE_VERSION);
    match frame {
        CompanionFrame::ListSessions => buf.push(tag::LIST_SESSIONS),
        CompanionFrame::SessionList { sessions } => {
            buf.push(tag::SESSION_LIST);
            if sessions.len() > MAX_SESSIONS {
                return Err(FrameError::TooLong {
                    field: "sessions",
                    len: sessions.len(),
                    max: MAX_SESSIONS,
                });
            }
            let count = u16::try_from(sessions.len()).map_err(|_| FrameError::TooLong {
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
        return Err(FrameError::TooLarge {
            len: buf.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    Ok(buf)
}

/// Decodes a bounded binary frame without panicking on any input byte sequence.
pub fn decode_frame(bytes: &[u8]) -> Result<CompanionFrame, FrameError> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge {
            len: bytes.len(),
            max: MAX_FRAME_BYTES,
        });
    }
    let mut cur = bytes;
    let magic = take_u8(&mut cur, "magic")?;
    if magic != MAGIC {
        return Err(FrameError::BadMagic);
    }
    let version = take_u8(&mut cur, "version")?;
    if version != WIRE_VERSION {
        return Err(FrameError::UnsupportedVersion {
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
                return Err(FrameError::TooLong {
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
        other => return Err(FrameError::UnknownTag(other)),
    };
    if !cur.is_empty() {
        return Err(FrameError::Trailing { extra: cur.len() });
    }
    Ok(frame)
}

/// One-time LAN pairing offer printed by `kraut remote-control` and scanned on the phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingOffer {
    pub host_name: String,
    pub host_id: String,
    pub alpn: String,
    pub secret_hex: String,
}

impl PairingOffer {
    /// Generates a fresh 256-bit pairing offer using the OS CSPRNG (`azlin-crypto`).
    pub fn generate(
        host_name: impl Into<String>,
        host_id: impl Into<String>,
    ) -> Result<Self, String> {
        let mut secret = [0_u8; PAIRING_SECRET_BYTES];
        let mut rng = OsRng;
        rng.fill(&mut secret)
            .map_err(|e| format!("failed to read OS entropy: {e}"))?;
        Ok(Self {
            host_name: host_name.into(),
            host_id: host_id.into(),
            alpn: ALPN.to_string(),
            secret_hex: crate::pqc_signing::hex_encode_bytes(&secret),
        })
    }

    /// Formats the offer as a compact QR-friendly URI.
    pub fn to_uri(&self) -> String {
        format!(
            "kraut-pair://v1/{}?name={}&secret={}",
            self.host_id,
            percent_encode_simple(&self.host_name),
            self.secret_hex
        )
    }

    /// Parses a `kraut-pair://v1/...` URI back into a [`PairingOffer`].
    pub fn parse_uri(uri: &str) -> Result<Self, String> {
        let rest = uri
            .trim()
            .strip_prefix("kraut-pair://v1/")
            .ok_or_else(|| "pairing URI must start with kraut-pair://v1/".to_string())?;
        let (host_id, query) = rest
            .split_once('?')
            .ok_or_else(|| "pairing URI missing query parameters".to_string())?;
        let mut name = String::new();
        let mut secret_hex = String::new();
        for pair in query.split('&') {
            if let Some(v) = pair.strip_prefix("name=") {
                name = v.replace("%20", " ");
            } else if let Some(v) = pair.strip_prefix("secret=") {
                secret_hex = v.to_string();
            }
        }
        if host_id.is_empty() || secret_hex.len() != PAIRING_SECRET_BYTES * 2 {
            return Err("pairing URI has invalid host_id or secret length".to_string());
        }
        let _ = crate::pqc_signing::hex_decode_bytes(&secret_hex)?;
        Ok(Self {
            host_name: if name.is_empty() {
                "Kraut Desktop".into()
            } else {
                name
            },
            host_id: host_id.to_string(),
            alpn: ALPN.to_string(),
            secret_hex,
        })
    }

    /// Returns the 6-digit SAS confirmation code for the `(host_id, phone_id)` pair.
    pub fn confirmation_code(&self, phone_id: &str) -> Result<String, String> {
        let secret = crate::pqc_signing::hex_decode_bytes(&self.secret_hex)?;
        let mac = hmac_sha256(
            &secret,
            format!("code|{}|{phone_id}", self.host_id).as_bytes(),
        );
        let num = u32::from_be_bytes([mac[0], mac[1], mac[2], mac[3]]) % 1_000_000;
        Ok(format!("{num:06}"))
    }

    /// Computes the HMAC-SHA256 pairing proof for a phone claiming `phone_id`.
    pub fn proof(&self, phone_id: &str) -> Result<[u8; 32], String> {
        let secret = crate::pqc_signing::hex_decode_bytes(&self.secret_hex)?;
        Ok(hmac_sha256(
            &secret,
            format!("proof|{}|{phone_id}", self.host_id).as_bytes(),
        ))
    }

    /// Constant-time verification of a peer's pairing proof.
    pub fn verify_proof(&self, phone_id: &str, claimed: &[u8; 32]) -> bool {
        let Ok(expected) = self.proof(phone_id) else {
            return false;
        };
        let mut diff = 0_u8;
        for (a, b) in expected.iter().zip(claimed.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}

fn percent_encode_simple(s: &str) -> String {
    s.replace(' ', "%20")
}

/// Minimal RFC 2104 HMAC-SHA256 using `sha2::Sha256` (no extra dependencies).
fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_pad = [0_u8; 64];
    if key.len() > 64 {
        let hashed = Sha256::digest(key);
        k_pad[..32].copy_from_slice(&hashed);
    } else {
        k_pad[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36_u8; 64];
    let mut opad = [0x5c_u8; 64];
    for i in 0..64 {
        ipad[i] ^= k_pad[i];
        opad[i] ^= k_pad[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let digest = outer.finalize();
    let mut out = [0_u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Default path for the companion pairing state (`~/.kraut/companion.json`).
pub fn companion_state_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kraut")
        .join("companion.json")
}

/// Saves the latest pairing offer to `path` (default: `~/.kraut/companion.json`).
pub fn save_pairing_offer(offer: &PairingOffer, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let json = serde_json::to_string_pretty(offer).map_err(|e| format!("serialize failed: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write {} failed: {e}", path.display()))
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
            Err(FrameError::Truncated { field: "magic" })
        );
        assert_eq!(decode_frame(&[0x00, 1, 27]), Err(FrameError::BadMagic));
        assert_eq!(
            decode_frame(&[MAGIC, 9, 27]),
            Err(FrameError::UnsupportedVersion { got: 9, ours: 1 })
        );
        assert_eq!(
            decode_frame(&[MAGIC, 1, 99]),
            Err(FrameError::UnknownTag(99))
        );
        assert_eq!(
            decode_frame(&[MAGIC, 1, tag::LIST_SESSIONS, 0xFF]),
            Err(FrameError::Trailing { extra: 1 })
        );
    }

    #[test]
    fn pairing_offer_uri_sas_code_and_proof_roundtrip() {
        let offer = PairingOffer::generate("My Mac", "host-abc123").expect("generate offer");
        let uri = offer.to_uri();
        let parsed = PairingOffer::parse_uri(&uri).expect("parse uri");
        assert_eq!(parsed.host_name, "My Mac");
        assert_eq!(parsed.host_id, "host-abc123");
        assert_eq!(parsed.secret_hex, offer.secret_hex);

        let code = offer.confirmation_code("phone-xyz").expect("code");
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|c| c.is_ascii_digit()));

        let proof = offer.proof("phone-xyz").expect("proof");
        assert!(offer.verify_proof("phone-xyz", &proof));
        assert!(!offer.verify_proof("phone-other", &proof));
        let mut tampered = proof;
        tampered[0] ^= 1;
        assert!(!offer.verify_proof("phone-xyz", &tampered));
    }
}
