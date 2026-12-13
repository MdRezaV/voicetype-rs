//! Theme tokens for the VoiceType overlay.
//!
//! The default palette is *nocturne*: the near-black card with the violet
//! undertone the floating HUD was designed around (ADR-0008).
//!
//! A theme can be selected by name (`overlay.theme = "nocturne"`) or by
//! pointing at a CSS file that uses GTK's `@define-color` syntax.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::config::normalize_path;

#[path = "theme_palettes.rs"]
mod palettes;

/// An RGBA colour with floats in `0.0..1.0` — the representation Cairo expects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: f64, g: f64, b: f64, a: f64) -> Rgba {
        Rgba { r, g, b, a }
    }

    /// The colour as the four floats Cairo wants.
    pub fn as_array(&self) -> [f64; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// An immutable set of overlay colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub background: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
    pub accent: Rgba,
    pub accent_alt: Rgba,
    pub recording: Rgba,
    pub paused: Rgba,
    pub processing: Rgba,
    pub error: Rgba,
    pub success: Rgba,
    pub bar_left: Rgba,
    pub bar_right: Rgba,
    pub shadow: Rgba,
}

impl Default for Palette {
    fn default() -> Self {
        palettes::NOCTURNE
    }
}

impl Palette {
    /// Return a copy with every colour's alpha replaced by `alpha`.
    pub fn with_alpha(&self, alpha: f64) -> Palette {
        Palette {
            background: Rgba::new(
                self.background.r,
                self.background.g,
                self.background.b,
                alpha,
            ),
            border: Rgba::new(self.border.r, self.border.g, self.border.b, alpha),
            text: Rgba::new(self.text.r, self.text.g, self.text.b, alpha),
            text_dim: Rgba::new(self.text_dim.r, self.text_dim.g, self.text_dim.b, alpha),
            accent: Rgba::new(self.accent.r, self.accent.g, self.accent.b, alpha),
            accent_alt: Rgba::new(
                self.accent_alt.r,
                self.accent_alt.g,
                self.accent_alt.b,
                alpha,
            ),
            recording: Rgba::new(self.recording.r, self.recording.g, self.recording.b, alpha),
            paused: Rgba::new(self.paused.r, self.paused.g, self.paused.b, alpha),
            processing: Rgba::new(
                self.processing.r,
                self.processing.g,
                self.processing.b,
                alpha,
            ),
            error: Rgba::new(self.error.r, self.error.g, self.error.b, alpha),
            success: Rgba::new(self.success.r, self.success.g, self.success.b, alpha),
            bar_left: Rgba::new(self.bar_left.r, self.bar_left.g, self.bar_left.b, alpha),
            bar_right: Rgba::new(self.bar_right.r, self.bar_right.g, self.bar_right.b, alpha),
            shadow: Rgba::new(self.shadow.r, self.shadow.g, self.shadow.b, alpha),
        }
    }

    /// The colours as a name → colour map.
    pub fn to_map(&self) -> BTreeMap<&'static str, Rgba> {
        let mut map = BTreeMap::new();
        map.insert("background", self.background);
        map.insert("border", self.border);
        map.insert("text", self.text);
        map.insert("text_dim", self.text_dim);
        map.insert("accent", self.accent);
        map.insert("accent_alt", self.accent_alt);
        map.insert("recording", self.recording);
        map.insert("paused", self.paused);
        map.insert("processing", self.processing);
        map.insert("error", self.error);
        map.insert("success", self.success);
        map.insert("bar_left", self.bar_left);
        map.insert("bar_right", self.bar_right);
        map.insert("shadow", self.shadow);
        map
    }

    /// Build a palette from a name → colour map (as read from a CSS file).
    pub fn from_map(base: &Palette, map: &BTreeMap<String, Rgba>) -> Option<Palette> {
        let mut palette = *base;
        let mut any = false;
        for (css_key, field) in CSS_COLOR_KEYS {
            if let Some(colour) = map.get(css_key) {
                match field {
                    "background" => palette.background = *colour,
                    "border" => palette.border = *colour,
                    "text" => palette.text = *colour,
                    "text_dim" => palette.text_dim = *colour,
                    "accent" => palette.accent = *colour,
                    "accent_alt" => palette.accent_alt = *colour,
                    "recording" => palette.recording = *colour,
                    "paused" => palette.paused = *colour,
                    "processing" => palette.processing = *colour,
                    "error" => palette.error = *colour,
                    "success" => palette.success = *colour,
                    "bar_left" => palette.bar_left = *colour,
                    "bar_right" => palette.bar_right = *colour,
                    "shadow" => palette.shadow = *colour,
                    _ => {}
                }
                any = true;
            }
        }
        if any {
            Some(palette)
        } else {
            None
        }
    }
}

/// The built-in palettes.
pub const PALETTES: [(&str, Palette); 8] = [
    ("nocturne", palettes::NOCTURNE),
    ("tokyo-night", palettes::TOKYO_NIGHT),
    ("tokyo-night-light", palettes::TOKYO_NIGHT_LIGHT),
    ("catppuccin-mocha", palettes::CATPPUCCIN_MOCHA),
    ("rose-pine", palettes::ROSE_PINE),
    ("nord", palettes::NORD),
    ("gruvbox-dark", palettes::GRUVBOX_DARK),
    ("dracula", palettes::DRACULA),
];

/// The names of the built-in palettes, sorted.
pub fn palette_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = PALETTES.iter().map(|(name, _)| *name).collect();
    names.sort();
    names
}

/// The palette the overlay uses when nothing else is configured.
pub const DEFAULT_PALETTE: &str = "nocturne";

/// Backwards-compatible aliases for the pre-1.0 `overlay.theme` values.
pub const ALIASES: [(&str, &str); 2] = [("dark", "tokyo-night"), ("light", "tokyo-night-light")];

/// Maps a CSS `@define-color` key onto a [`Palette`] field.
pub const CSS_COLOR_KEYS: [(&str, &str); 14] = [
    ("background-color", "background"),
    ("border-color", "border"),
    ("text-color", "text"),
    ("text-dim-color", "text_dim"),
    ("accent-color", "accent"),
    ("accent-alt-color", "accent_alt"),
    ("recording-color", "recording"),
    ("paused-color", "paused"),
    ("processing-color", "processing"),
    ("error-color", "error"),
    ("success-color", "success"),
    ("bar-color-left", "bar_left"),
    ("bar-color-right", "bar_right"),
    ("shadow-color", "shadow"),
];

fn palette_by_name(name: &str) -> Option<Palette> {
    PALETTES
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, palette)| *palette)
}

/// Convert `#rgb` / `#rrggbb` / `#rrggbbaa` to an RGBA float colour.
pub fn hex_to_rgba(value: &str) -> Result<Rgba, String> {
    let raw = value.trim();
    let digits = raw.strip_prefix('#').unwrap_or(raw);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!(
            "invalid hex colour: {}",
            crate::config::py_repr_str(value)
        ));
    }
    let mut digits = digits.to_string();
    match digits.len() {
        3 | 4 => {
            digits = digits.chars().flat_map(|c| [c, c]).collect();
        }
        6 | 8 => {}
        _ => {
            return Err(format!(
                "invalid hex colour: {}",
                crate::config::py_repr_str(value)
            ))
        }
    }
    let byte = |index: usize| -> f64 {
        u8::from_str_radix(&digits[index..index + 2], 16).unwrap_or(0) as f64 / 255.0
    };
    let alpha = if digits.len() == 8 { byte(6) } else { 1.0 };
    Ok(Rgba::new(byte(0), byte(2), byte(4), alpha))
}

/// Extract the `@define-color name #hex;` declarations of a CSS file.
pub fn parse_css_colors(path: &Path) -> BTreeMap<String, Rgba> {
    let mut colors = BTreeMap::new();
    let Ok(content) = std::fs::read_to_string(path) else {
        return colors;
    };
    for (name, value) in css_color_declarations(&content) {
        if let Ok(colour) = hex_to_rgba(&value) {
            colors.insert(name, colour);
        }
    }
    colors
}

/// The `@define-color name #hex;` declarations of a CSS text.
///
/// The pattern of the original is `@define-color\s+([\w-]+)\s+(#[0-9a-fA-F]{3,8})\s*;`.
pub fn css_color_declarations(content: &str) -> Vec<(String, String)> {
    use crate::unicode::{is_space, is_word};
    let chars: Vec<char> = content.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !content[byte_index(&chars, i)..].starts_with("@define-color") {
            i += 1;
            continue;
        }
        i += "@define-color".len();
        let _name_start = i;
        while i < chars.len() && is_space(chars[i]) {
            i += 1;
        }
        let name_end = i;
        while i < chars.len() && (is_word(chars[i]) || chars[i] == '-') {
            i += 1;
        }
        if i == name_end {
            continue;
        }
        let name: String = chars[name_end..i].iter().collect();
        let value_start = i;
        while i < chars.len() && is_space(chars[i]) {
            i += 1;
        }
        if i == value_start {
            continue;
        }
        let hex_start = i;
        if i < chars.len() && chars[i] == '#' {
            i += 1;
        }
        let digits_start = i;
        while i < chars.len() && chars[i].is_ascii_hexdigit() && i - digits_start < 8 {
            i += 1;
        }
        let digits = i - digits_start;
        if !(3..=8).contains(&digits) {
            continue;
        }
        let mut j = i;
        while j < chars.len() && is_space(chars[j]) {
            j += 1;
        }
        if j >= chars.len() || chars[j] != ';' {
            continue;
        }
        let value: String = chars[hex_start..i].iter().collect();
        out.push((name, value));
        i = j + 1;
    }
    out
}

/// The byte offset of the character at `index`.
fn byte_index(chars: &[char], index: usize) -> usize {
    chars[..index].iter().map(|c| c.len_utf8()).sum()
}

/// Build a palette from a CSS file, starting from `base`.
pub fn palette_from_css(path: &Path, base: &Palette) -> Option<Palette> {
    let colors = parse_css_colors(path);
    if colors.is_empty() {
        return None;
    }
    Palette::from_map(base, &colors)
}

/// Resolve an `overlay.theme` value to a palette.
pub fn resolve_palette(name: &str, base: Option<&Palette>) -> Palette {
    let key = name.trim();
    if key.is_empty() {
        return palette_by_name(DEFAULT_PALETTE).unwrap_or_default();
    }
    if let Some((_, alias)) = ALIASES
        .iter()
        .find(|(alias, _)| *alias == key.to_lowercase())
    {
        return palette_by_name(alias).unwrap_or_default();
    }
    if let Some(palette) = palette_by_name(&key.to_lowercase()) {
        return palette;
    }
    let candidate = normalize_path(&crate::config::expanduser(Path::new(key)));
    if candidate.extension().map(|e| e == "css").unwrap_or(false) && candidate.exists() {
        let fallback = palette_by_name(DEFAULT_PALETTE).unwrap_or_default();
        let base = base.copied().unwrap_or(fallback);
        return palette_from_css(&candidate, &base).unwrap_or(fallback);
    }
    palette_by_name(DEFAULT_PALETTE).unwrap_or_default()
}

/// The accent colour, honouring the `overlay.accent` override.
///
/// An empty value keeps the palette's accent; an unparsable one is ignored
/// (with a warning) rather than taking the overlay down.
pub fn resolve_accent(palette: &Palette, accent: &str) -> Rgba {
    let value = accent.trim();
    if value.is_empty() {
        return palette.accent;
    }
    match hex_to_rgba(value) {
        Ok(colour) => colour,
        Err(_) => {
            crate::log::get_logger("theme").warning(&format!(
                "invalid overlay.accent {}; using the palette accent",
                crate::config::py_repr_str(accent)
            ));
            palette.accent
        }
    }
}

/// Apply the accent override and the surface opacity to `palette`.
///
/// The opacity scales the alpha of the background colour, which is the card
/// the whole HUD is drawn on; the palette's own alpha is kept, so a
/// translucent palette stays translucent.
pub fn style_palette(palette: &Palette, accent: &str, opacity: f64) -> Palette {
    let mut styled = *palette;
    styled.accent = resolve_accent(palette, accent);
    let factor = opacity.clamp(0.0, 1.0);
    styled.background = Rgba::new(
        styled.background.r,
        styled.background.g,
        styled.background.b,
        styled.background.a * factor,
    );
    styled
}

/// Holds the active palette and can reload it from disk.
pub struct Theme {
    name: String,
    palette: Palette,
}

impl Theme {
    pub fn new(name: &str) -> Theme {
        Theme {
            name: name.to_string(),
            palette: resolve_palette(name, None),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Re-resolve the palette from disk and return it.
    pub fn reload(&mut self) -> Palette {
        self.palette = resolve_palette(&self.name, None);
        self.palette
    }

    /// Switch to a different theme and return the new palette.
    pub fn set_name(&mut self, name: &str) -> Palette {
        self.name = name.to_string();
        self.reload()
    }
}

/// Polls a theme file for changes so edits apply without a daemon restart.
pub struct ThemeWatcher {
    pub path: PathBuf,
    on_change: Option<Box<dyn Fn() + Send + Sync>>,
    last_mtime: Option<std::time::SystemTime>,
}

impl ThemeWatcher {
    pub fn new(path: &Path) -> ThemeWatcher {
        ThemeWatcher {
            path: path.to_path_buf(),
            on_change: None,
            last_mtime: mtime(path),
        }
    }

    /// The callback that runs when the file changes.
    pub fn on_change(&mut self, callback: Box<dyn Fn() + Send + Sync>) {
        self.on_change = Some(callback);
    }

    /// Poll once synchronously.  Returns true when the file changed.
    pub fn check_now(&mut self) -> bool {
        let current = mtime(&self.path);
        if current == self.last_mtime {
            return false;
        }
        self.last_mtime = current;
        if let Some(callback) = &self.on_change {
            callback();
        }
        true
    }
}

fn mtime(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_colour_is_converted() {
        let colour = hex_to_rgba("#7aa2f7").unwrap();
        assert!((colour.r - 0.47843137254901963).abs() < 1e-12);
        assert_eq!(colour.a, 1.0);
        assert!(hex_to_rgba("nope").is_err());
    }

    #[test]
    fn a_palette_is_resolved_by_name() {
        assert_eq!(resolve_palette("dracula", None).accent.r, 0.627);
        assert_eq!(resolve_palette("DRACULA", None).accent.r, 0.627);
        assert_eq!(resolve_palette("dark", None), palettes::TOKYO_NIGHT);
        assert_eq!(resolve_palette("", None), palettes::NOCTURNE);
        assert_eq!(resolve_palette("nope", None), palettes::NOCTURNE);
    }
}
