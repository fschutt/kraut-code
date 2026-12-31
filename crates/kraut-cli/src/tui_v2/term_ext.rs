//! Zero-dependency modern terminal protocol extensions (all pure-safe Rust).
//!
//! Covers:
//! - `OSC 9;4` tab/dock progress bar (Ghostty, Windows Terminal, iTerm2, WezTerm, ConEmu)
//! - `OSC 99` / `OSC 777` / `OSC 9` desktop notifications (Kitty, Ghostty, WezTerm, Foot, iTerm2, WT)
//! - `OSC 52` clipboard write fallback for SSH / tmux sessions (with inline base64)
//! - Safe `DECSET 2026` synchronized draw helper (`crossterm` `BeginSynchronizedUpdate` / `EndSynchronizedUpdate`)
//! - Safe Kitty Keyboard Protocol (`PushKeyboardEnhancementFlags` / `PopKeyboardEnhancementFlags`)

use std::io::{self, Write};

/// Terminal tab / window progress bar state (`OSC 9;4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermProgress {
    Clear,
    Normal(u8),
    Error,
    Indeterminate,
    Paused,
}

/// Emits an `OSC 9;4` progress sequence (ignored cleanly by terminals without support).
pub fn write_progress<W: Write>(w: &mut W, state: TermProgress) -> io::Result<()> {
    let (code, pct) = match state {
        TermProgress::Clear => (0, 0),
        TermProgress::Normal(p) => (1, p.min(100)),
        TermProgress::Error => (2, 100),
        TermProgress::Indeterminate => (3, 0),
        TermProgress::Paused => (4, 100),
    };
    write!(w, "\x1b]9;4;{code};{pct}\x07")?;
    w.flush()
}

/// Strips control bytes and OSC delimiters so untrusted text can never inject escapes.
pub fn sanitize_osc_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if out.chars().count() >= max_chars {
            break;
        }
        if ch.is_control() || ch == ';' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

/// Emits a desktop notification using the best protocol supported by the current terminal.
pub fn write_notification<W: Write>(w: &mut W, title: &str, body: &str) -> io::Result<()> {
    let t = sanitize_osc_text(title, 80);
    let b = sanitize_osc_text(body, 200);
    if b.is_empty() && t.is_empty() {
        return Ok(());
    }
    let is_kitty_or_ghostty = std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var("TERM_PROGRAM")
            .ok()
            .is_some_and(|p| p.eq_ignore_ascii_case("ghostty") || p.eq_ignore_ascii_case("kitty"));
    let is_wezterm = std::env::var("TERM_PROGRAM")
        .ok()
        .is_some_and(|p| p.eq_ignore_ascii_case("wezterm"));
    if is_kitty_or_ghostty {
        write!(w, "\x1b]99;i=1:d=0;{t}\x1b\\\x1b]99;i=1:d=1;{b}\x1b\\")?;
    } else if is_wezterm {
        write!(w, "\x1b]777;notify;{t};{b}\x07")?;
    } else {
        write!(w, "\x1b]9;{t}: {b}\x07")?;
    }
    w.flush()
}

/// Inline RFC 4648 standard base64 encoder (avoids adding `base64` dep to `kraut-cli`).
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk.first().copied().unwrap_or(0));
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Writes UTF-8 text to the terminal clipboard via `OSC 52` (works over SSH / tmux).
#[allow(dead_code)]
pub fn write_osc52_clipboard<W: Write>(w: &mut W, text: &str) -> io::Result<()> {
    let encoded = encode_base64(text.as_bytes());
    if std::env::var_os("TMUX").is_some() {
        write!(w, "\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\")?;
    } else {
        write!(w, "\x1b]52;c;{encoded}\x07")?;
    }
    w.flush()
}

/// Returns true for terminals known to support Kitty Keyboard Protocol safely
/// without needing a blocking startup query before `EventStream` starts.
pub fn should_push_kitty_keyboard() -> bool {
    if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var_os("WT_SESSION").is_some()
    {
        return true;
    }
    if let Ok(tp) = std::env::var("TERM_PROGRAM") {
        let low = tp.to_ascii_lowercase();
        if low.contains("ghostty")
            || low.contains("kitty")
            || low.contains("iterm")
            || low.contains("alacritty")
            || low.contains("wezterm")
        {
            return true;
        }
    }
    std::env::var("TERM")
        .ok()
        .is_some_and(|t| t.contains("kitty") || t.contains("ghostty") || t.contains("foot"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_and_sanitizes_osc_text() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"kraut"), "a3JhdXQ=");
        assert_eq!(sanitize_osc_text("hi;\x07\x1bthere", 32), "hi   there");
    }

    #[test]
    fn formats_osc_progress_sequences() {
        let mut buf = Vec::new();
        assert!(write_progress(&mut buf, TermProgress::Indeterminate).is_ok());
        assert_eq!(buf, b"\x1b]9;4;3;0\x07");
        buf.clear();
        assert!(write_progress(&mut buf, TermProgress::Paused).is_ok());
        assert_eq!(buf, b"\x1b]9;4;4;100\x07");
        buf.clear();
        assert!(write_progress(&mut buf, TermProgress::Clear).is_ok());
        assert_eq!(buf, b"\x1b]9;4;0;0\x07");
    }
}
