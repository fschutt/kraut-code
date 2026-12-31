use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::StatefulProtocol;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Maximum number of PNG attachment previews cached and rendered concurrently.
pub const MAX_PREVIEW_IMAGES: usize = 4;

/// Maximum PNG file size loaded for inline terminal preview (16 MiB).
pub const MAX_PREVIEW_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Height in terminal rows reserved for the compact PNG preview strip.
pub const PREVIEW_STRIP_HEIGHT: u16 = 4;

/// Detects the terminal image protocol solely from environment variables so we
/// never block on stdio queries during TUI startup.
pub fn detect_protocol_type_from_env() -> ProtocolType {
    if std::env::var_os("KITTY_WINDOW_ID").is_some_and(|v| !v.is_empty())
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some_and(|v| !v.is_empty())
    {
        return ProtocolType::Kitty;
    }
    if let Some(term_program) = std::env::var_os("TERM_PROGRAM") {
        let lower = term_program.to_string_lossy().to_ascii_lowercase();
        if lower.contains("kitty") || lower.contains("ghostty") || lower.contains("wezterm") {
            return ProtocolType::Kitty;
        }
        if lower.contains("iterm") {
            return ProtocolType::Iterm2;
        }
    }
    ProtocolType::Halfblocks
}

/// Non-blocking cache of decoded PNG attachment preview protocols.
pub struct ImagePreviewCache {
    picker: Picker,
    entries: Vec<(PathBuf, StatefulProtocol)>,
    in_flight: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
}

impl Default for ImagePreviewCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ImagePreviewCache {
    /// Creates a new preview cache without blocking on terminal stdio queries.
    pub fn new() -> Self {
        let mut picker = Picker::from_fontsize((8, 16));
        picker.set_protocol_type(detect_protocol_type_from_env());
        Self {
            picker,
            entries: Vec::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.entries.iter().any(|(p, _)| p == path)
    }

    pub fn is_in_flight(&self, path: &Path) -> bool {
        self.in_flight.contains(path)
    }

    pub fn is_failed(&self, path: &Path) -> bool {
        self.failed.contains(path)
    }

    pub fn mark_in_flight(&mut self, path: PathBuf) {
        self.in_flight.insert(path);
    }

    pub fn get_mut(&mut self, path: &Path) -> Option<&mut StatefulProtocol> {
        self.entries
            .iter_mut()
            .find(|(p, _)| p == path)
            .map(|(_, proto)| proto)
    }

    pub fn finish_load(&mut self, path: PathBuf, maybe_img: Option<image::DynamicImage>) {
        self.in_flight.remove(&path);
        if let Some(dyn_img) = maybe_img {
            self.failed.remove(&path);
            self.insert_decoded(path, dyn_img);
        } else {
            if self.failed.len() >= 64 {
                self.failed.clear();
            }
            self.failed.insert(path);
        }
    }

    pub fn insert_decoded(&mut self, path: PathBuf, dyn_img: image::DynamicImage) {
        if let Some(pos) = self.entries.iter().position(|(p, _)| p == &path) {
            self.entries.remove(pos);
        }
        while self.entries.len() >= MAX_PREVIEW_IMAGES {
            self.entries.remove(0);
        }
        let protocol = self.picker.new_resize_protocol(dyn_img);
        self.entries.push((path, protocol));
    }
}

/// Extracts up to [`MAX_PREVIEW_IMAGES`] unique `@<path>` tokens ending in `.png`
/// (case-insensitive), stopping each token at whitespace and stripping trailing punctuation.
pub fn extract_png_attachments(input: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for token in input.split_whitespace() {
        let Some(raw) = token.strip_prefix('@') else {
            continue;
        };
        let trimmed = raw.trim_end_matches([',', ';', ':', ')', ']', '"', '\'']);
        if trimmed.is_empty() {
            continue;
        }
        let is_png = Path::new(trimmed)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
        if !is_png {
            continue;
        }
        let path = PathBuf::from(trimmed);
        if !out.contains(&path) {
            out.push(path);
            if out.len() >= MAX_PREVIEW_IMAGES {
                break;
            }
        }
    }
    out
}

/// Reads and decodes a regular PNG file up to [`MAX_PREVIEW_FILE_BYTES`].
pub fn load_png_file(path: &Path) -> Option<image::DynamicImage> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_PREVIEW_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if (bytes.len() as u64) > MAX_PREVIEW_FILE_BYTES {
        return None;
    }
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()
}
