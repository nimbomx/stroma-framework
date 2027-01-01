//! The look of the pages that Stroma draws: by default, the colours and controls of Blood.

/// The seven colours of a page, as `0xRRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// The ground of the page and the inside of the fields.
    pub bg: u32,
    /// Cards and bars.
    pub surface: u32,
    /// The edges of cards.
    pub border: u32,
    /// The letters.
    pub text: u32,
    /// The letters of less importance.
    pub muted: u32,
    /// Hairlines, and the edges of fields and checkboxes.
    pub subtle: u32,
    /// The main button, what is switched on, and the focus ring.
    pub accent: u32,
}

impl Palette {
    /// For people whose system is in dark mode.
    pub const DARK: Self = Self { bg: 0x111113, surface: 0x18181b, border: 0x27272a, text: 0xf4f4f5, muted: 0xa1a1aa, subtle: 0x71717a, accent: 0xdc2626 };
    /// For people whose system is in light mode.
    pub const LIGHT: Self = Self { bg: 0xffffff, surface: 0xf4f4f5, border: 0xe4e4e7, text: 0x18181b, muted: 0x52525b, subtle: 0x71717a, accent: 0xdc2626 };
}

/// How the pages of a project look. Change only what you need: `Theme { font: "Georgia, serif", ..Theme::default() }`.
#[derive(Debug, Clone)]
pub struct Theme {
    /// In light mode. Put the same in both to have only one look.
    pub light: Palette,
    /// In dark mode.
    pub dark: Palette,
    /// The `font-family` of the text.
    pub font: &'static str,
    /// CSS that goes last, for what the colours and the font cannot change.
    pub extra: &'static str,
}

impl Default for Theme {
    fn default() -> Self {
        Self { light: Palette::LIGHT, dark: Palette::DARK, font: "system-ui, -apple-system, \"Segoe UI\", sans-serif", extra: "" }
    }
}

fn luminance(c: u32) -> f64 {
    let ch = |shift: u32| {
        let x = f64::from((c >> shift) & 255) / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// White or near-black, whichever reads better on `ground`.
fn ink(ground: u32) -> u32 {
    let white = contrast(0xffffff, ground);
    if white >= 4.5 || white >= contrast(0x111113, ground) { 0xffffff } else { 0x111113 }
}

impl Theme {
    /// The whole style sheet: the colours, the controls, and what the project adds.
    pub fn css(&self) -> String {
        let (l, d) = (&self.light, &self.dark);
        // A pressed button moves away from its letters, so they never get harder to read...
        let away = |c| if ink(c) == 0xffffff { 0x000000 } else { 0xffffff };
        let pairs = [
            ("bg", l.bg, d.bg),
            ("surface", l.surface, d.surface),
            ("border", l.border, d.border),
            ("text", l.text, d.text),
            ("muted", l.muted, d.muted),
            ("subtle", l.subtle, d.subtle),
            ("accent", l.accent, d.accent),
            ("on-accent", ink(l.accent), ink(d.accent)),
            ("press", away(l.accent), away(d.accent)),
            ("danger", 0x8e3e3a, 0xfb9890),
            ("ok", 0x206b38, 0x7ccd8e),
            ("warn", 0x7e4f04, 0xe0ae57),
        ];
        let colours: String = pairs.iter().map(|(n, l, d)| format!("--{n}: light-dark(#{l:06x}, #{d:06x}); ")).collect();
        format!(
            ":root {{ color-scheme: light dark; {colours}--space-xs: 4px; --space-sm: 8px; --space-md: 12px; --space-lg: 16px; --space-xl: 24px; --space-2xl: 32px; --radius-sm: 4px; --radius-md: 6px; --radius-lg: 8px; --radius-xl: 12px; --hairline: 1px; --focus: 2px; --font: {}; }}\n{}{}",
            self.font,
            include_str!("ui.css"),
            self.extra
        )
    }
}
