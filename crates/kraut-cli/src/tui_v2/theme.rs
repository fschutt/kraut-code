use ratatui::style::Color;
use std::fmt;
use std::str::FromStr;

/// Available color themes for the Kraut Code TUI.
/// Mirrors Claude Code's `/theme` & `/color` choices with Kraut Code defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeId {
    #[default]
    Kraut,
    Dark,
    Light,
    Ansi,
    Monokai,
    Dracula,
    Nord,
    Solarized,
}

impl ThemeId {
    pub const ALL: &'static [ThemeId] = &[
        ThemeId::Kraut,
        ThemeId::Dark,
        ThemeId::Light,
        ThemeId::Ansi,
        ThemeId::Monokai,
        ThemeId::Dracula,
        ThemeId::Nord,
        ThemeId::Solarized,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kraut => "kraut",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Ansi => "ansi",
            Self::Monokai => "monokai",
            Self::Dracula => "dracula",
            Self::Nord => "nord",
            Self::Solarized => "solarized",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Kraut => "Kraut (default)",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Ansi => "ANSI (16-color)",
            Self::Monokai => "Monokai",
            Self::Dracula => "Dracula",
            Self::Nord => "Nord",
            Self::Solarized => "Solarized",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Kraut => "Warm terracotta & sage green on deep slate",
            Self::Dark => "Clean dark canvas with coral highlights",
            Self::Light => "Crisp high-contrast light terminal theme",
            Self::Ansi => "Native 16-color ANSI terminal palette",
            Self::Monokai => "Monokai Pro warm charcoal and brights",
            Self::Dracula => "Dracula violet, cyan, and pink accents",
            Self::Nord => "Arctic Nord frost and muted slate tones",
            Self::Solarized => "Solarized Dark balanced contrast palette",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn palette(self) -> Theme {
        Theme::from_id(self)
    }
}

impl fmt::Display for ThemeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ThemeId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "kraut" | "default" => Ok(Self::Kraut),
            "dark" => Ok(Self::Dark),
            "light" => Ok(Self::Light),
            "ansi" | "16" | "ansi16" => Ok(Self::Ansi),
            "monokai" => Ok(Self::Monokai),
            "dracula" => Ok(Self::Dracula),
            "nord" => Ok(Self::Nord),
            "solarized" | "solarized-dark" => Ok(Self::Solarized),
            other => Err(format!(
                "unknown theme '{other}' (expected: kraut, dark, light, ansi, monokai, dracula, nord, solarized)"
            )),
        }
    }
}

/// Semantic color palette used across all screens and modals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub id: ThemeId,
    pub bg: Color,
    pub fg: Color,
    pub fg_muted: Color,
    pub fg_dim: Color,
    pub rule: Color,
    pub accent: Color,
    pub accent_secondary: Color,
    pub user_prompt: Color,
    pub user_bg: Color,
    pub code_fg: Color,
    pub code_bg: Color,
    pub selection_bg: Color,
    pub selection_fg: Color,
    pub modal_bg: Color,
    pub modal_border: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    pub effort_low: Color,
    pub effort_medium: Color,
    pub effort_high: Color,
    pub effort_xhigh: Color,
    pub effort_max: Color,
    pub mode_bypass: Color,
    pub mode_auto: Color,
    pub mode_accept_edits: Color,
    pub mode_plan: Color,
    pub mode_manual: Color,
    pub mode_dont_ask: Color,
    pub diff_add_fg: Color,
    pub diff_add_bg: Color,
    pub diff_del_fg: Color,
    pub diff_del_bg: Color,
    pub diff_hunk_fg: Color,
    pub chart_system: Color,
    pub chart_context: Color,
    pub chart_messages: Color,
    pub chart_thinking: Color,
    pub chart_tools: Color,
    pub chart_free: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self::kraut()
    }
}

/// Returns `true` when the terminal supports 24-bit RGB ANSI colors.
/// macOS Terminal.app (`TERM_PROGRAM=Apple_Terminal`) only supports 256-color unless
/// `COLORTERM=truecolor|24bit` is explicitly set.
pub fn supports_truecolor() -> bool {
    if let Ok(ct) = std::env::var("COLORTERM") {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("truecolor") || lower.contains("24bit") {
            return true;
        }
    }
    !matches!(
        std::env::var("TERM_PROGRAM").ok().as_deref(),
        Some("Apple_Terminal")
    )
}

/// Detects a light terminal background from standard environment hints (`COLORFGBG`,
/// `TERM_BACKGROUND`) so default contrast remains legible on both light and dark terminals.
pub fn detect_terminal_is_light() -> bool {
    if let Ok(tb) = std::env::var("TERM_BACKGROUND") {
        let lower = tb.trim().to_ascii_lowercase();
        if lower == "light" {
            return true;
        }
        if lower == "dark" {
            return false;
        }
    }
    if let Ok(cfg) = std::env::var("COLORFGBG")
        && let Some(bg_str) = cfg.split(';').next_back()
        && let Ok(bg) = bg_str.trim().parse::<u8>()
    {
        return matches!(bg, 7 | 15 | 244..=255);
    }
    false
}

/// Converts 24-bit RGB into the nearest xterm 256-color index by comparing both the
/// 6x6x6 color cube and the 24-step grayscale ramp (avoiding floor-rounding washed-out grays).
pub fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let nearest_level = |v: u8| -> (u8, u8) {
        let mut best_i = 0u8;
        let mut best_d = u8::MAX;
        for (i, &lv) in LEVELS.iter().enumerate() {
            let d = v.abs_diff(lv);
            if d < best_d {
                best_d = d;
                best_i = i as u8;
            }
        }
        (best_i, LEVELS[best_i as usize])
    };
    let (ri, rv) = nearest_level(r);
    let (gi, gv) = nearest_level(g);
    let (bi, bv) = nearest_level(b);
    let cube_idx = 16 + 36 * ri + 6 * gi + bi;
    let dist_sq = |a: u8, c: u8| -> u32 {
        let d = u32::from(a.abs_diff(c));
        d * d
    };
    let cube_err = dist_sq(r, rv) + dist_sq(g, gv) + dist_sq(b, bv);

    let avg = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let gray_step = avg.saturating_sub(8).div_ceil(10).min(23) as u8;
    let gray_val = 8 + gray_step * 10;
    let gray_err = dist_sq(r, gray_val) + dist_sq(g, gray_val) + dist_sq(b, gray_val);

    if gray_err < cube_err {
        232 + gray_step
    } else {
        cube_idx
    }
}

fn downconvert_color(c: Color, truecolor: bool) -> Color {
    if truecolor {
        return c;
    }
    match c {
        Color::Rgb(r, g, b) => Color::Indexed(rgb_to_ansi256(r, g, b)),
        other => other,
    }
}

impl Theme {
    /// Adapts RGB palette entries to xterm 256-color when running on terminals without
    /// 24-bit truecolor support (e.g. macOS Terminal.app).
    pub fn for_terminal(mut self) -> Self {
        let tc = supports_truecolor();
        if tc {
            return self;
        }
        self.bg = downconvert_color(self.bg, false);
        self.fg = downconvert_color(self.fg, false);
        self.fg_muted = downconvert_color(self.fg_muted, false);
        self.fg_dim = downconvert_color(self.fg_dim, false);
        self.rule = downconvert_color(self.rule, false);
        self.accent = downconvert_color(self.accent, false);
        self.accent_secondary = downconvert_color(self.accent_secondary, false);
        self.user_prompt = downconvert_color(self.user_prompt, false);
        self.user_bg = downconvert_color(self.user_bg, false);
        self.code_fg = downconvert_color(self.code_fg, false);
        self.code_bg = downconvert_color(self.code_bg, false);
        self.selection_bg = downconvert_color(self.selection_bg, false);
        self.selection_fg = downconvert_color(self.selection_fg, false);
        self.modal_bg = downconvert_color(self.modal_bg, false);
        self.modal_border = downconvert_color(self.modal_border, false);
        self.success = downconvert_color(self.success, false);
        self.warning = downconvert_color(self.warning, false);
        self.error = downconvert_color(self.error, false);
        self.info = downconvert_color(self.info, false);
        self.effort_low = downconvert_color(self.effort_low, false);
        self.effort_medium = downconvert_color(self.effort_medium, false);
        self.effort_high = downconvert_color(self.effort_high, false);
        self.effort_xhigh = downconvert_color(self.effort_xhigh, false);
        self.effort_max = downconvert_color(self.effort_max, false);
        self.mode_bypass = downconvert_color(self.mode_bypass, false);
        self.mode_auto = downconvert_color(self.mode_auto, false);
        self.mode_accept_edits = downconvert_color(self.mode_accept_edits, false);
        self.mode_plan = downconvert_color(self.mode_plan, false);
        self.mode_manual = downconvert_color(self.mode_manual, false);
        self.mode_dont_ask = downconvert_color(self.mode_dont_ask, false);
        self.diff_add_fg = downconvert_color(self.diff_add_fg, false);
        self.diff_add_bg = downconvert_color(self.diff_add_bg, false);
        self.diff_del_fg = downconvert_color(self.diff_del_fg, false);
        self.diff_del_bg = downconvert_color(self.diff_del_bg, false);
        self.diff_hunk_fg = downconvert_color(self.diff_hunk_fg, false);
        self.chart_system = downconvert_color(self.chart_system, false);
        self.chart_context = downconvert_color(self.chart_context, false);
        self.chart_messages = downconvert_color(self.chart_messages, false);
        self.chart_thinking = downconvert_color(self.chart_thinking, false);
        self.chart_tools = downconvert_color(self.chart_tools, false);
        self.chart_free = downconvert_color(self.chart_free, false);
        self
    }

    pub fn from_id(id: ThemeId) -> Self {
        match id {
            ThemeId::Kraut => Self::kraut(),
            ThemeId::Dark => Self::dark(),
            ThemeId::Light => Self::light(),
            ThemeId::Ansi => Self::ansi(),
            ThemeId::Monokai => Self::monokai(),
            ThemeId::Dracula => Self::dracula(),
            ThemeId::Nord => Self::nord(),
            ThemeId::Solarized => Self::solarized(),
        }
    }

    pub fn kraut() -> Self {
        Self {
            id: ThemeId::Kraut,
            bg: Color::Reset,
            fg: Color::Rgb(244, 242, 236),
            fg_muted: Color::Rgb(192, 190, 184),
            fg_dim: Color::Rgb(142, 140, 134),
            rule: Color::Rgb(108, 106, 100),
            accent: Color::Rgb(235, 132, 92), // warm terracotta
            accent_secondary: Color::Rgb(142, 204, 132), // crisp sage green
            user_prompt: Color::Rgb(235, 132, 92),
            user_bg: Color::Rgb(42, 42, 40),
            code_fg: Color::Rgb(186, 226, 178),
            code_bg: Color::Rgb(40, 44, 40),
            selection_bg: Color::Rgb(58, 56, 52),
            selection_fg: Color::Rgb(255, 252, 245),
            modal_bg: Color::Rgb(28, 28, 27),
            modal_border: Color::Rgb(120, 118, 112),
            success: Color::Rgb(122, 218, 128),
            warning: Color::Rgb(238, 192, 104),
            error: Color::Rgb(238, 114, 122),
            info: Color::Rgb(132, 188, 244),
            effort_low: Color::Rgb(140, 140, 136),
            effort_medium: Color::Rgb(122, 168, 216),
            effort_high: Color::Rgb(138, 179, 128),
            effort_xhigh: Color::Rgb(217, 119, 87),
            effort_max: Color::Rgb(235, 190, 96),
            mode_bypass: Color::Rgb(224, 108, 138),
            mode_auto: Color::Rgb(126, 198, 124),
            mode_accept_edits: Color::Rgb(122, 168, 216),
            mode_plan: Color::Rgb(138, 192, 196),
            mode_manual: Color::Rgb(154, 152, 146),
            mode_dont_ask: Color::Rgb(229, 181, 103),
            diff_add_fg: Color::Rgb(144, 218, 140),
            diff_add_bg: Color::Rgb(28, 48, 30),
            diff_del_fg: Color::Rgb(238, 130, 136),
            diff_del_bg: Color::Rgb(54, 28, 30),
            diff_hunk_fg: Color::Rgb(122, 168, 216),
            chart_system: Color::Rgb(122, 168, 216),
            chart_context: Color::Rgb(138, 179, 128),
            chart_messages: Color::Rgb(217, 119, 87),
            chart_thinking: Color::Rgb(186, 148, 212),
            chart_tools: Color::Rgb(229, 181, 103),
            chart_free: Color::Rgb(62, 62, 60),
        }
    }

    pub fn dark() -> Self {
        Self {
            id: ThemeId::Dark,
            bg: Color::Reset,
            fg: Color::Rgb(235, 235, 235),
            fg_muted: Color::Rgb(150, 150, 156),
            fg_dim: Color::Rgb(102, 102, 108),
            rule: Color::Rgb(74, 74, 80),
            accent: Color::Rgb(224, 122, 95),
            accent_secondary: Color::Rgb(129, 178, 229),
            user_prompt: Color::Rgb(224, 122, 95),
            user_bg: Color::Rgb(40, 40, 44),
            code_fg: Color::Rgb(149, 200, 240),
            code_bg: Color::Rgb(34, 34, 38),
            selection_bg: Color::Rgb(52, 54, 64),
            selection_fg: Color::Rgb(255, 255, 255),
            modal_bg: Color::Rgb(24, 24, 28),
            modal_border: Color::Rgb(88, 88, 96),
            success: Color::Rgb(115, 201, 145),
            warning: Color::Rgb(238, 198, 102),
            error: Color::Rgb(238, 108, 112),
            info: Color::Rgb(129, 178, 229),
            effort_low: Color::Rgb(140, 140, 148),
            effort_medium: Color::Rgb(129, 178, 229),
            effort_high: Color::Rgb(115, 201, 145),
            effort_xhigh: Color::Rgb(204, 148, 238),
            effort_max: Color::Rgb(238, 198, 102),
            mode_bypass: Color::Rgb(238, 112, 148),
            mode_auto: Color::Rgb(115, 201, 145),
            mode_accept_edits: Color::Rgb(129, 178, 229),
            mode_plan: Color::Rgb(112, 204, 204),
            mode_manual: Color::Rgb(150, 150, 156),
            mode_dont_ask: Color::Rgb(238, 198, 102),
            diff_add_fg: Color::Rgb(136, 218, 158),
            diff_add_bg: Color::Rgb(24, 48, 34),
            diff_del_fg: Color::Rgb(242, 128, 132),
            diff_del_bg: Color::Rgb(54, 24, 28),
            diff_hunk_fg: Color::Rgb(129, 178, 229),
            chart_system: Color::Rgb(129, 178, 229),
            chart_context: Color::Rgb(115, 201, 145),
            chart_messages: Color::Rgb(224, 122, 95),
            chart_thinking: Color::Rgb(204, 148, 238),
            chart_tools: Color::Rgb(238, 198, 102),
            chart_free: Color::Rgb(60, 60, 66),
        }
    }

    pub fn light() -> Self {
        Self {
            id: ThemeId::Light,
            bg: Color::Rgb(250, 249, 245),
            fg: Color::Rgb(34, 34, 32),
            fg_muted: Color::Rgb(96, 96, 92),
            fg_dim: Color::Rgb(136, 136, 132),
            rule: Color::Rgb(206, 204, 196),
            accent: Color::Rgb(192, 82, 48),
            accent_secondary: Color::Rgb(56, 122, 68),
            user_prompt: Color::Rgb(192, 82, 48),
            user_bg: Color::Rgb(238, 236, 228),
            code_fg: Color::Rgb(42, 98, 148),
            code_bg: Color::Rgb(236, 234, 226),
            selection_bg: Color::Rgb(224, 218, 206),
            selection_fg: Color::Rgb(20, 20, 18),
            modal_bg: Color::Rgb(245, 244, 238),
            modal_border: Color::Rgb(176, 172, 164),
            success: Color::Rgb(40, 128, 64),
            warning: Color::Rgb(168, 112, 12),
            error: Color::Rgb(186, 44, 52),
            info: Color::Rgb(36, 102, 176),
            effort_low: Color::Rgb(118, 118, 114),
            effort_medium: Color::Rgb(36, 102, 176),
            effort_high: Color::Rgb(40, 128, 64),
            effort_xhigh: Color::Rgb(148, 56, 176),
            effort_max: Color::Rgb(168, 112, 12),
            mode_bypass: Color::Rgb(178, 38, 88),
            mode_auto: Color::Rgb(40, 128, 64),
            mode_accept_edits: Color::Rgb(36, 102, 176),
            mode_plan: Color::Rgb(24, 124, 134),
            mode_manual: Color::Rgb(96, 96, 92),
            mode_dont_ask: Color::Rgb(168, 112, 12),
            diff_add_fg: Color::Rgb(28, 110, 48),
            diff_add_bg: Color::Rgb(222, 242, 224),
            diff_del_fg: Color::Rgb(162, 34, 42),
            diff_del_bg: Color::Rgb(248, 226, 226),
            diff_hunk_fg: Color::Rgb(36, 102, 176),
            chart_system: Color::Rgb(36, 102, 176),
            chart_context: Color::Rgb(40, 128, 64),
            chart_messages: Color::Rgb(192, 82, 48),
            chart_thinking: Color::Rgb(148, 56, 176),
            chart_tools: Color::Rgb(168, 112, 12),
            chart_free: Color::Rgb(218, 216, 208),
        }
    }

    pub fn ansi() -> Self {
        Self {
            id: ThemeId::Ansi,
            bg: Color::Reset,
            fg: Color::White,
            fg_muted: Color::Gray,
            fg_dim: Color::DarkGray,
            rule: Color::DarkGray,
            accent: Color::Yellow,
            accent_secondary: Color::Green,
            user_prompt: Color::Cyan,
            user_bg: Color::Reset,
            code_fg: Color::Cyan,
            code_bg: Color::Reset,
            selection_bg: Color::Blue,
            selection_fg: Color::White,
            modal_bg: Color::Black,
            modal_border: Color::Gray,
            success: Color::Green,
            warning: Color::Yellow,
            error: Color::Red,
            info: Color::Cyan,
            effort_low: Color::Gray,
            effort_medium: Color::Cyan,
            effort_high: Color::Green,
            effort_xhigh: Color::Magenta,
            effort_max: Color::Yellow,
            mode_bypass: Color::LightMagenta,
            mode_auto: Color::Green,
            mode_accept_edits: Color::Cyan,
            mode_plan: Color::Blue,
            mode_manual: Color::Gray,
            mode_dont_ask: Color::Yellow,
            diff_add_fg: Color::Green,
            diff_add_bg: Color::Reset,
            diff_del_fg: Color::Red,
            diff_del_bg: Color::Reset,
            diff_hunk_fg: Color::Cyan,
            chart_system: Color::Cyan,
            chart_context: Color::Green,
            chart_messages: Color::Yellow,
            chart_thinking: Color::Magenta,
            chart_tools: Color::Blue,
            chart_free: Color::DarkGray,
        }
    }

    pub fn monokai() -> Self {
        Self {
            id: ThemeId::Monokai,
            bg: Color::Rgb(39, 40, 34),
            fg: Color::Rgb(248, 248, 242),
            fg_muted: Color::Rgb(166, 162, 140),
            fg_dim: Color::Rgb(117, 113, 94),
            rule: Color::Rgb(73, 72, 62),
            accent: Color::Rgb(253, 151, 31),
            accent_secondary: Color::Rgb(166, 226, 46),
            user_prompt: Color::Rgb(249, 38, 114),
            user_bg: Color::Rgb(50, 51, 44),
            code_fg: Color::Rgb(102, 217, 239),
            code_bg: Color::Rgb(46, 47, 40),
            selection_bg: Color::Rgb(68, 68, 56),
            selection_fg: Color::Rgb(255, 255, 248),
            modal_bg: Color::Rgb(34, 35, 30),
            modal_border: Color::Rgb(117, 113, 94),
            success: Color::Rgb(166, 226, 46),
            warning: Color::Rgb(230, 219, 116),
            error: Color::Rgb(249, 38, 114),
            info: Color::Rgb(102, 217, 239),
            effort_low: Color::Rgb(117, 113, 94),
            effort_medium: Color::Rgb(102, 217, 239),
            effort_high: Color::Rgb(166, 226, 46),
            effort_xhigh: Color::Rgb(174, 129, 255),
            effort_max: Color::Rgb(253, 151, 31),
            mode_bypass: Color::Rgb(249, 38, 114),
            mode_auto: Color::Rgb(166, 226, 46),
            mode_accept_edits: Color::Rgb(102, 217, 239),
            mode_plan: Color::Rgb(174, 129, 255),
            mode_manual: Color::Rgb(166, 162, 140),
            mode_dont_ask: Color::Rgb(230, 219, 116),
            diff_add_fg: Color::Rgb(166, 226, 46),
            diff_add_bg: Color::Rgb(42, 54, 32),
            diff_del_fg: Color::Rgb(249, 38, 114),
            diff_del_bg: Color::Rgb(62, 32, 42),
            diff_hunk_fg: Color::Rgb(102, 217, 239),
            chart_system: Color::Rgb(102, 217, 239),
            chart_context: Color::Rgb(166, 226, 46),
            chart_messages: Color::Rgb(253, 151, 31),
            chart_thinking: Color::Rgb(174, 129, 255),
            chart_tools: Color::Rgb(230, 219, 116),
            chart_free: Color::Rgb(73, 72, 62),
        }
    }

    pub fn dracula() -> Self {
        Self {
            id: ThemeId::Dracula,
            bg: Color::Rgb(40, 42, 54),
            fg: Color::Rgb(248, 248, 242),
            fg_muted: Color::Rgb(168, 174, 200),
            fg_dim: Color::Rgb(98, 114, 164),
            rule: Color::Rgb(68, 71, 90),
            accent: Color::Rgb(189, 147, 249),
            accent_secondary: Color::Rgb(80, 250, 123),
            user_prompt: Color::Rgb(255, 121, 198),
            user_bg: Color::Rgb(50, 53, 68),
            code_fg: Color::Rgb(139, 233, 253),
            code_bg: Color::Rgb(46, 48, 62),
            selection_bg: Color::Rgb(68, 71, 90),
            selection_fg: Color::Rgb(255, 255, 255),
            modal_bg: Color::Rgb(33, 34, 44),
            modal_border: Color::Rgb(98, 114, 164),
            success: Color::Rgb(80, 250, 123),
            warning: Color::Rgb(241, 250, 140),
            error: Color::Rgb(255, 85, 85),
            info: Color::Rgb(139, 233, 253),
            effort_low: Color::Rgb(98, 114, 164),
            effort_medium: Color::Rgb(139, 233, 253),
            effort_high: Color::Rgb(80, 250, 123),
            effort_xhigh: Color::Rgb(189, 147, 249),
            effort_max: Color::Rgb(255, 184, 108),
            mode_bypass: Color::Rgb(255, 121, 198),
            mode_auto: Color::Rgb(80, 250, 123),
            mode_accept_edits: Color::Rgb(139, 233, 253),
            mode_plan: Color::Rgb(189, 147, 249),
            mode_manual: Color::Rgb(168, 174, 200),
            mode_dont_ask: Color::Rgb(241, 250, 140),
            diff_add_fg: Color::Rgb(80, 250, 123),
            diff_add_bg: Color::Rgb(32, 56, 44),
            diff_del_fg: Color::Rgb(255, 110, 110),
            diff_del_bg: Color::Rgb(64, 34, 42),
            diff_hunk_fg: Color::Rgb(139, 233, 253),
            chart_system: Color::Rgb(139, 233, 253),
            chart_context: Color::Rgb(80, 250, 123),
            chart_messages: Color::Rgb(255, 121, 198),
            chart_thinking: Color::Rgb(189, 147, 249),
            chart_tools: Color::Rgb(255, 184, 108),
            chart_free: Color::Rgb(68, 71, 90),
        }
    }

    pub fn nord() -> Self {
        Self {
            id: ThemeId::Nord,
            bg: Color::Rgb(46, 52, 64),
            fg: Color::Rgb(236, 239, 244),
            fg_muted: Color::Rgb(165, 176, 194),
            fg_dim: Color::Rgb(108, 120, 142),
            rule: Color::Rgb(67, 76, 94),
            accent: Color::Rgb(136, 192, 208),
            accent_secondary: Color::Rgb(163, 190, 140),
            user_prompt: Color::Rgb(129, 161, 193),
            user_bg: Color::Rgb(59, 66, 82),
            code_fg: Color::Rgb(143, 188, 187),
            code_bg: Color::Rgb(52, 59, 72),
            selection_bg: Color::Rgb(67, 76, 94),
            selection_fg: Color::Rgb(236, 239, 244),
            modal_bg: Color::Rgb(40, 45, 56),
            modal_border: Color::Rgb(76, 86, 106),
            success: Color::Rgb(163, 190, 140),
            warning: Color::Rgb(235, 203, 139),
            error: Color::Rgb(191, 97, 106),
            info: Color::Rgb(129, 161, 193),
            effort_low: Color::Rgb(108, 120, 142),
            effort_medium: Color::Rgb(129, 161, 193),
            effort_high: Color::Rgb(163, 190, 140),
            effort_xhigh: Color::Rgb(180, 142, 173),
            effort_max: Color::Rgb(235, 203, 139),
            mode_bypass: Color::Rgb(191, 97, 106),
            mode_auto: Color::Rgb(163, 190, 140),
            mode_accept_edits: Color::Rgb(136, 192, 208),
            mode_plan: Color::Rgb(180, 142, 173),
            mode_manual: Color::Rgb(165, 176, 194),
            mode_dont_ask: Color::Rgb(235, 203, 139),
            diff_add_fg: Color::Rgb(163, 190, 140),
            diff_add_bg: Color::Rgb(46, 62, 52),
            diff_del_fg: Color::Rgb(208, 114, 122),
            diff_del_bg: Color::Rgb(68, 44, 52),
            diff_hunk_fg: Color::Rgb(136, 192, 208),
            chart_system: Color::Rgb(129, 161, 193),
            chart_context: Color::Rgb(163, 190, 140),
            chart_messages: Color::Rgb(208, 135, 112),
            chart_thinking: Color::Rgb(180, 142, 173),
            chart_tools: Color::Rgb(235, 203, 139),
            chart_free: Color::Rgb(67, 76, 94),
        }
    }

    pub fn solarized() -> Self {
        Self {
            id: ThemeId::Solarized,
            bg: Color::Rgb(0, 43, 54),
            fg: Color::Rgb(238, 232, 213),
            fg_muted: Color::Rgb(147, 161, 161),
            fg_dim: Color::Rgb(101, 123, 131),
            rule: Color::Rgb(7, 54, 66),
            accent: Color::Rgb(203, 75, 22),
            accent_secondary: Color::Rgb(133, 153, 0),
            user_prompt: Color::Rgb(38, 139, 210),
            user_bg: Color::Rgb(7, 54, 66),
            code_fg: Color::Rgb(42, 161, 152),
            code_bg: Color::Rgb(7, 54, 66),
            selection_bg: Color::Rgb(7, 54, 66),
            selection_fg: Color::Rgb(253, 246, 227),
            modal_bg: Color::Rgb(0, 35, 44),
            modal_border: Color::Rgb(88, 110, 117),
            success: Color::Rgb(133, 153, 0),
            warning: Color::Rgb(181, 137, 0),
            error: Color::Rgb(220, 50, 47),
            info: Color::Rgb(38, 139, 210),
            effort_low: Color::Rgb(101, 123, 131),
            effort_medium: Color::Rgb(38, 139, 210),
            effort_high: Color::Rgb(133, 153, 0),
            effort_xhigh: Color::Rgb(211, 54, 130),
            effort_max: Color::Rgb(181, 137, 0),
            mode_bypass: Color::Rgb(211, 54, 130),
            mode_auto: Color::Rgb(133, 153, 0),
            mode_accept_edits: Color::Rgb(38, 139, 210),
            mode_plan: Color::Rgb(42, 161, 152),
            mode_manual: Color::Rgb(147, 161, 161),
            mode_dont_ask: Color::Rgb(181, 137, 0),
            diff_add_fg: Color::Rgb(133, 153, 0),
            diff_add_bg: Color::Rgb(10, 54, 42),
            diff_del_fg: Color::Rgb(220, 50, 47),
            diff_del_bg: Color::Rgb(58, 36, 40),
            diff_hunk_fg: Color::Rgb(38, 139, 210),
            chart_system: Color::Rgb(38, 139, 210),
            chart_context: Color::Rgb(133, 153, 0),
            chart_messages: Color::Rgb(203, 75, 22),
            chart_thinking: Color::Rgb(108, 113, 196),
            chart_tools: Color::Rgb(181, 137, 0),
            chart_free: Color::Rgb(7, 54, 66),
        }
    }

    /// Returns a distinct, deterministic display color for a given provider ID/name,
    /// adapted for light and 16-color ANSI themes.
    pub fn provider_color(&self, provider: &str) -> Color {
        let p = provider.trim().to_ascii_lowercase();
        let is_ansi = self.id == ThemeId::Ansi;
        let is_light = self.id == ThemeId::Light;

        if p.contains("anthropic") || p == "ant" || p.contains("claude") {
            if is_ansi {
                Color::Yellow
            } else if is_light {
                Color::Rgb(190, 82, 34)
            } else {
                Color::Rgb(235, 130, 82)
            }
        } else if p.contains("openai") || p == "oai" || p.contains("codex") {
            if is_ansi {
                Color::Green
            } else if is_light {
                Color::Rgb(22, 134, 78)
            } else {
                Color::Rgb(92, 204, 146)
            }
        } else if p.contains("antigravity") {
            if is_ansi {
                Color::Magenta
            } else if is_light {
                Color::Rgb(108, 66, 194)
            } else {
                Color::Rgb(170, 142, 250)
            }
        } else if p.contains("google") || p.contains("gemini") || p.contains("vertex") {
            if is_ansi {
                Color::Blue
            } else if is_light {
                Color::Rgb(32, 98, 204)
            } else {
                Color::Rgb(96, 168, 252)
            }
        } else if p.contains("kimi") || p.contains("moonshot") {
            if is_ansi {
                Color::LightRed
            } else if is_light {
                Color::Rgb(190, 48, 62)
            } else {
                Color::Rgb(248, 113, 128)
            }
        } else if p.contains("openrouter") || p == "or" {
            if is_ansi {
                Color::Magenta
            } else if is_light {
                Color::Rgb(108, 66, 194)
            } else {
                Color::Rgb(170, 142, 250)
            }
        } else if p.contains("groq") {
            if is_ansi {
                Color::LightRed
            } else if is_light {
                Color::Rgb(186, 102, 8)
            } else {
                Color::Rgb(245, 162, 36)
            }
        } else if p.contains("deepseek") {
            if is_ansi {
                Color::Cyan
            } else if is_light {
                Color::Rgb(12, 122, 168)
            } else {
                Color::Rgb(58, 192, 248)
            }
        } else if p.contains("venice") {
            if is_ansi {
                Color::LightMagenta
            } else if is_light {
                Color::Rgb(176, 46, 112)
            } else {
                Color::Rgb(244, 116, 182)
            }
        } else if p.contains("zai") || p.contains("glm") || p.contains("zhipu") {
            if is_ansi {
                Color::LightGreen
            } else if is_light {
                Color::Rgb(84, 138, 12)
            } else {
                Color::Rgb(164, 228, 62)
            }
        } else if p.contains("opencode") {
            if is_ansi {
                Color::Cyan
            } else if is_light {
                Color::Rgb(16, 128, 116)
            } else {
                Color::Rgb(46, 212, 192)
            }
        } else if p.contains("nvidia") {
            if is_ansi {
                Color::Green
            } else if is_light {
                Color::Rgb(74, 122, 0)
            } else {
                Color::Rgb(126, 198, 28)
            }
        } else if p.contains("github") || p.contains("copilot") {
            if is_ansi {
                Color::White
            } else if is_light {
                Color::Rgb(72, 88, 112)
            } else {
                Color::Rgb(176, 188, 210)
            }
        } else if p.contains("ollama")
            || p.contains("hf")
            || p.contains("local")
            || p.contains("unsloth")
            || p.contains("hetzner")
        {
            if is_ansi {
                Color::Gray
            } else if is_light {
                Color::Rgb(132, 96, 56)
            } else {
                Color::Rgb(214, 182, 140)
            }
        } else {
            // Deterministic hash fallback so any custom provider keeps a stable color.
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in p.bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            if is_ansi {
                const PALETTE: [Color; 6] = [
                    Color::Cyan,
                    Color::Yellow,
                    Color::Green,
                    Color::Magenta,
                    Color::Blue,
                    Color::LightRed,
                ];
                PALETTE[(h as usize) % PALETTE.len()]
            } else if is_light {
                const PALETTE: [Color; 6] = [
                    Color::Rgb(24, 118, 148),
                    Color::Rgb(166, 88, 32),
                    Color::Rgb(42, 132, 74),
                    Color::Rgb(124, 62, 168),
                    Color::Rgb(36, 92, 186),
                    Color::Rgb(176, 52, 78),
                ];
                PALETTE[(h as usize) % PALETTE.len()]
            } else {
                const PALETTE: [Color; 6] = [
                    Color::Rgb(90, 200, 224),
                    Color::Rgb(236, 152, 86),
                    Color::Rgb(118, 210, 140),
                    Color::Rgb(192, 138, 240),
                    Color::Rgb(110, 168, 248),
                    Color::Rgb(242, 118, 136),
                ];
                PALETTE[(h as usize) % PALETTE.len()]
            }
        }
    }
}
