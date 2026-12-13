//! The floating HUD: the card, its states, and the waveform that signs it.
//!
//! Everything in this module is pure: no GTK, no cairo.  The card has a
//! **fixed size** — it does not follow the text it holds — and the text lives
//! in a fixed box inside it that rolls through the text.

use std::time::Instant;

use super::animations::AutoGain;
use super::easing::{clamp, ease_in_out, mix_rgba, progress};
use super::theme::Palette;

/// What the card is currently showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudState {
    Listening,
    Transcribing,
    Translating,
    Translated,
    Done,
    Ready,
    Error,
    Notice,
}

/// The label every state shows.
pub fn state_label(state: HudState) -> &'static str {
    match state {
        HudState::Listening => "LISTENING",
        HudState::Transcribing => "TRANSCRIBING",
        HudState::Translating => "TRANSLATING",
        HudState::Translated => "TRANSLATED",
        HudState::Done => "DONE",
        HudState::Ready => "READY",
        HudState::Error => "ERROR",
        HudState::Notice => "NOTICE",
    }
}

/// The states whose waveform carries activity rather than audio.
pub const BUSY_STATES: [HudState; 2] = [HudState::Transcribing, HudState::Translating];

/// The status label of `state`.
pub fn hud_label(state: HudState) -> &'static str {
    state_label(state)
}

/// The colour that represents `state`.
pub fn hud_color(palette: &Palette, state: HudState) -> [f64; 4] {
    match state {
        HudState::Listening | HudState::Translated | HudState::Done => palette.success.as_array(),
        HudState::Transcribing | HudState::Translating => palette.accent.as_array(),
        HudState::Error => palette.error.as_array(),
        HudState::Notice => palette.paused.as_array(),
        HudState::Ready => palette.text_dim.as_array(),
    }
}

/// The card's inner surface: the card's own colour, pushed towards black.
pub fn inner_surface(palette: &Palette) -> [f64; 4] {
    mix_rgba(
        palette.background.as_array(),
        [0.0, 0.0, 0.0, 1.0],
        0.32,
    )
}

/// The point sizes of the card's three texts: `(primary, status, secondary)`.
pub fn hud_font_sizes(configured: f64, system_size: f64) -> (f64, f64, f64) {
    let primary = if configured > 0.0 {
        configured
    } else {
        clamp(system_size, 10.0, 12.5)
    };
    (primary, primary * 0.72, primary * 0.86)
}

/// The card's geometry, in surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudMetrics {
    pub padding_x: f64,
    pub padding_y: f64,
    pub radius: f64,
    /// The transparent margin around the card, so its shadow is not clipped.
    pub surface_margin: f64,
    pub dot_radius: f64,
    pub dot_gap: f64,
    pub language_gap: f64,
    pub language_padding: f64,
    pub language_padding_y: f64,
    pub stack_gap: f64,
    pub text_gap: f64,
    pub wave_gap: f64,
    pub wave_height: f64,
    pub wave_bar_width: f64,
    pub wave_gap_x: f64,
    pub wave_bars: usize,
    pub wave_min_height: f64,
    /// How long a state change takes, in seconds.
    pub transition: f64,
}

impl Default for HudMetrics {
    fn default() -> Self {
        HudMetrics {
            padding_x: 16.0,
            padding_y: 14.0,
            radius: 20.0,
            surface_margin: 9.0,
            dot_radius: 3.0,
            dot_gap: 7.0,
            language_gap: 9.0,
            language_padding: 6.0,
            language_padding_y: 2.0,
            stack_gap: 11.0,
            text_gap: 7.0,
            wave_gap: 13.0,
            wave_height: 20.0,
            wave_bar_width: 2.5,
            wave_gap_x: 3.0,
            wave_bars: 19,
            wave_min_height: 2.0,
            transition: 0.20,
        }
    }
}

impl HudMetrics {
    /// The width the whole waveform occupies.
    pub fn wave_width(&self) -> f64 {
        self.wave_bars as f64 * self.wave_bar_width
            + (self.wave_bars as f64 - 1.0) * self.wave_gap_x
    }
}

/// What the card shows right now.
#[derive(Debug, Clone, PartialEq)]
pub struct HudContent {
    pub state: HudState,
    /// The text the card leads with: the speech, or the translation.
    pub primary: String,
    /// The text that supports it.
    pub secondary: String,
    /// The language of the translation ("GERMAN"), when it is known.
    pub language: String,
    /// The status label; empty means the state's own label.
    pub label: String,
}

impl HudContent {
    pub fn new(state: HudState) -> HudContent {
        HudContent {
            state,
            primary: String::new(),
            secondary: String::new(),
            language: String::new(),
            label: String::new(),
        }
    }
}

/// What the caller measured for one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HudMeasures {
    pub status_width: f64,
    pub status_height: f64,
    pub language_width: f64,
}

/// Where everything sits, relative to the card's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudFrame {
    pub width: f64,
    pub height: f64,
    pub status_y: f64,
    pub status_height: f64,
    pub dot_center: (f64, f64),
    pub label_x: f64,
    pub label_y: f64,
    pub language: (f64, f64, f64, f64),
    /// The window the text rolls through: `(x, y, width, height)`.
    pub text_box: (f64, f64, f64, f64),
    pub wave: (f64, f64, f64, f64),
}

impl HudFrame {
    /// Whether the card shows a waveform.
    pub fn has_wave(&self) -> bool {
        self.wave.3 > 0.0
    }
}

/// Lay the card out for one frame.
pub fn hud_layout(
    content: &HudContent,
    measures: &HudMeasures,
    metrics: &HudMetrics,
    width: f64,
    height: f64,
    line_height: f64,
) -> HudFrame {
    let pad_x = metrics.padding_x;
    let pad_y = metrics.padding_y;

    let status_height = f64::max(measures.status_height, metrics.dot_radius * 2.0);
    let label_x = pad_x + metrics.dot_radius * 2.0 + metrics.dot_gap;
    let language_width = if content.language.is_empty() {
        0.0
    } else {
        measures.language_width + metrics.language_padding * 2.0
    };

    let furniture = pad_y * 2.0
        + status_height
        + metrics.stack_gap
        + f64::max(line_height, 0.0)
        + metrics.wave_gap
        + metrics.wave_height;
    let card_width = f64::max(width, pad_x * 2.0);
    let card_height = f64::max(height, furniture);

    let text_y = pad_y + status_height + metrics.stack_gap;
    let wave_y = card_height - pad_y - metrics.wave_height;
    let text_height = f64::max(0.0, wave_y - metrics.wave_gap - text_y);

    let wave_height = if matches!(
        content.state,
        HudState::Listening | HudState::Transcribing | HudState::Translating | HudState::Translated
    ) {
        metrics.wave_height
    } else {
        0.0
    };
    let wave_x = (card_width - metrics.wave_width()) / 2.0;

    let mut language_x = label_x + measures.status_width + metrics.language_gap;
    language_x = f64::min(language_x, card_width - pad_x - language_width);
    let language_y = pad_y - metrics.language_padding_y;
    let language_height = status_height + metrics.language_padding_y * 2.0;

    HudFrame {
        width: card_width,
        height: card_height,
        status_y: pad_y,
        status_height,
        dot_center: (pad_x + metrics.dot_radius, pad_y + status_height / 2.0),
        label_x,
        label_y: pad_y,
        language: (language_x, language_y, language_width, language_height),
        text_box: (pad_x, text_y, card_width - pad_x * 2.0, text_height),
        wave: (wave_x, wave_y, metrics.wave_width(), wave_height),
    }
}

/// The card's text box: a fixed window the text rolls through.
pub struct TextTicker {
    pub metrics: HudMetrics,
    /// How long a roll takes, in seconds.
    pub duration: f64,
    current: (String, String),
    previous: Option<(String, String)>,
    started_at: f64,
    progress: f64,
    scroll: f64,
    target: f64,
    roll: f64,
    previous_scroll: f64,
    tau: f64,
    clock: Box<dyn Fn() -> f64>,
}

impl TextTicker {
    /// How quickly the box catches up with the newest line, in seconds.
    pub const LIVE_SCROLL_TAU: f64 = 0.09;
    /// How quickly a finished document drifts through the box, in seconds.
    pub const DRIFT_SCROLL_TAU: f64 = 1.10;

    /// The ticker with the system clock.
    pub fn new(metrics: HudMetrics) -> TextTicker {
        TextTicker::with_clock(metrics, || Instant::now().elapsed().as_secs_f64())
    }

    /// The ticker with an injected clock.
    pub fn with_clock(metrics: HudMetrics, clock: impl Fn() -> f64 + 'static) -> TextTicker {
        let now = clock();
        TextTicker {
            duration: metrics.transition,
            metrics,
            current: (String::new(), String::new()),
            previous: None,
            started_at: now,
            progress: 1.0,
            scroll: 0.0,
            target: 0.0,
            roll: 0.0,
            previous_scroll: 0.0,
            tau: Self::DRIFT_SCROLL_TAU,
            clock: Box::new(clock),
        }
    }

    /// The document in the box: the main text and the one below it.
    pub fn current(&self) -> &(String, String) {
        &self.current
    }

    /// The document that is rolling out, while one is.
    pub fn previous(&self) -> Option<&(String, String)> {
        self.previous.as_ref()
    }

    /// How far the roll has come: 0 = the old text is leaving, 1 = settled.
    pub fn progress(&self) -> f64 {
        self.progress
    }

    /// How far the document has scrolled inside the box, in pixels.
    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    /// How far the leaving document had scrolled, in pixels.
    pub fn previous_scroll(&self) -> f64 {
        self.previous_scroll
    }

    /// How far one roll carries the text, in pixels.
    pub fn roll(&self) -> f64 {
        self.roll
    }

    /// Put a new document into the box.  Returns true when it changed.
    pub fn set(&mut self, primary: &str, secondary: &str, instant: bool, live: bool) -> bool {
        let document = (primary.to_string(), secondary.to_string());
        if document == self.current {
            return false;
        }
        if instant {
            self.previous = None;
            self.progress = 1.0;
        } else {
            self.previous = Some(self.current.clone());
            self.previous_scroll = self.scroll;
            self.scroll = 0.0;
            self.target = 0.0;
            self.progress = 0.0;
            self.started_at = (self.clock)();
        }
        self.tau = if live {
            Self::LIVE_SCROLL_TAU
        } else {
            Self::DRIFT_SCROLL_TAU
        };
        self.current = document;
        true
    }

    /// How far one roll carries the text.
    pub fn set_roll(&mut self, distance: f64) {
        self.roll = f64::max(0.0, distance);
    }

    /// Empty the box: the next session starts at the top of it.
    pub fn reset(&mut self) {
        self.current = (String::new(), String::new());
        self.previous = None;
        self.progress = 1.0;
        self.scroll = 0.0;
        self.target = 0.0;
    }

    /// How much of the document does not fit into the box.
    pub fn set_overflow(&mut self, overflow: f64) {
        self.target = f64::max(0.0, overflow);
    }

    /// Move the ticker on: the roll and the scroll.
    pub fn advance(&mut self, dt: f64) {
        if self.previous.is_some() {
            let t = progress((self.clock)() - self.started_at, self.duration, 0.0);
            self.progress = ease_in_out(t);
            if t >= 1.0 {
                self.previous = None;
            }
        }
        if self.duration <= 0.0 {
            self.scroll = self.target;
            return;
        }
        let factor = 1.0 - (-f64::max(0.0, dt) / self.tau).exp();
        self.scroll += (self.target - self.scroll) * factor;
    }
}

/// Swaps a value in and out over a short, eased transition.
pub struct Crossfade {
    pub duration: f64,
    previous: Option<String>,
    current: Option<String>,
    started_at: f64,
    clock: Box<dyn Fn() -> f64>,
}

impl Crossfade {
    /// The crossfade with the system clock.
    pub fn new(duration: f64) -> Crossfade {
        Crossfade::with_clock(duration, || Instant::now().elapsed().as_secs_f64())
    }

    /// The crossfade with an injected clock.
    pub fn with_clock(duration: f64, clock: impl Fn() -> f64 + 'static) -> Crossfade {
        let now = clock();
        Crossfade {
            duration: f64::max(0.0, duration),
            previous: None,
            current: None,
            started_at: now,
            clock: Box::new(clock),
        }
    }

    pub fn current(&self) -> Option<&String> {
        self.current.as_ref()
    }

    pub fn previous(&self) -> Option<&String> {
        self.previous.as_ref()
    }

    /// Set the value.  Returns true when it changed.
    pub fn set(&mut self, value: Option<&str>, instant: bool) -> bool {
        let value = value.map(|v| v.to_string());
        if value == self.current {
            return false;
        }
        self.previous = if instant { None } else { self.current.clone() };
        self.current = value;
        self.started_at = (self.clock)();
        true
    }

    /// The opacity of the old and the new value.
    pub fn alphas(&self, now: f64) -> (f64, f64) {
        if self.current.is_none() {
            return (0.0, 0.0);
        }
        if self.previous.is_none() {
            return (0.0, 1.0);
        }
        let t = progress(now - self.started_at, self.duration, 0.0);
        let eased = ease_in_out(t);
        (1.0 - eased, eased)
    }
}

/// Eases a colour towards a new one instead of snapping to it.
pub struct ColorTween {
    pub duration: f64,
    from: [f64; 4],
    to: [f64; 4],
    started_at: f64,
    known: bool,
    clock: Box<dyn Fn() -> f64>,
}

impl ColorTween {
    /// The tween with the system clock.
    pub fn new(duration: f64) -> ColorTween {
        ColorTween::with_clock(duration, || Instant::now().elapsed().as_secs_f64())
    }

    /// The tween with an injected clock.
    pub fn with_clock(duration: f64, clock: impl Fn() -> f64 + 'static) -> ColorTween {
        let now = clock();
        ColorTween {
            duration: f64::max(0.0, duration),
            from: [0.0, 0.0, 0.0, 1.0],
            to: [0.0, 0.0, 0.0, 1.0],
            started_at: now,
            known: false,
            clock: Box::new(clock),
        }
    }

    /// Start a move towards `color`.  Returns true when it changed.
    pub fn set(&mut self, color: [f64; 4]) -> bool {
        if color == self.to {
            return false;
        }
        if !self.known {
            self.known = true;
            self.from = color;
            self.to = color;
            self.started_at = (self.clock)();
            return true;
        }
        self.from = self.value((self.clock)());
        self.to = color;
        self.started_at = (self.clock)();
        true
    }

    /// The colour of this frame.
    pub fn value(&self, now: f64) -> [f64; 4] {
        if self.duration <= 0.0 {
            return self.to;
        }
        let t = ease_in_out(progress(now - self.started_at, self.duration, 0.0));
        mix_rgba(self.from, self.to, t)
    }
}

/// Resample `values` down to `count` points with linear interpolation.
pub fn resample(values: &[f64], count: usize) -> Vec<f64> {
    let n = values.len();
    if count == 0 {
        return Vec::new();
    }
    if n == 0 {
        return vec![0.0; count];
    }
    if n == count {
        return values.to_vec();
    }
    if n == 1 {
        return vec![values[0]; count];
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let pos = index as f64 * (n - 1) as f64 / (count - 1) as f64;
        let low = pos.floor() as usize;
        let high = std::cmp::min(low + 1, n - 1);
        let frac = pos - low as f64;
        out.push(values[low] * (1.0 - frac) + values[high] * frac);
    }
    out
}

/// The bar heights of the card's waveform.
pub struct Waveform {
    pub metrics: HudMetrics,
    heights: Vec<f64>,
    phase: f64,
    last: f64,
    gain: AutoGain,
    /// When the desktop (or the user) asks for less motion, the bars jump to
    /// their target instead of gliding there.
    pub animated: bool,
    clock: Box<dyn Fn() -> f64>,
}

impl Waveform {
    /// Radians per second the travelling wave advances.
    pub const PHASE_RATE: f64 = 4.2;
    /// How fast a bar rises, and how fast it falls back.
    pub const RISE: f64 = 16.0;
    pub const FALL: f64 = 7.0;
    /// The height a settled bar keeps.
    pub const SETTLED: f64 = 0.06;
    /// The quiet floor the bars never fall below while the microphone is open.
    pub const FLOOR: f64 = 0.08;

    /// The waveform with the system clock.
    pub fn new(metrics: HudMetrics) -> Waveform {
        Waveform::with_clock(metrics, || Instant::now().elapsed().as_secs_f64())
    }

    /// The waveform with an injected clock.
    pub fn with_clock(metrics: HudMetrics, clock: impl Fn() -> f64 + 'static) -> Waveform {
        let now = clock();
        Waveform {
            heights: vec![0.0; metrics.wave_bars],
            phase: 0.0,
            last: now,
            gain: AutoGain::new(4.0, 0.002),
            animated: true,
            metrics,
            clock: Box::new(clock),
        }
    }

    /// The bar heights of this frame, `0..1`.
    pub fn heights(&self) -> &[f64] {
        &self.heights
    }

    /// Forget everything: the next session starts from silence.
    pub fn reset(&mut self) {
        self.heights = vec![0.0; self.heights.len()];
        self.gain.reset();
    }

    /// Advance the waveform by one frame.
    pub fn update(&mut self, state: HudState, level: f64, history: &[f64], dt: Option<f64>) {
        let dt = match dt {
            Some(dt) => f64::min(0.1, f64::max(0.0, dt)),
            None => {
                let now = (self.clock)();
                let dt = f64::min(0.1, f64::max(0.0, now - self.last));
                self.last = now;
                dt
            }
        };
        let dt = if self.animated { dt } else { 0.0 };
        self.phase = (self.phase + dt * Self::PHASE_RATE) % (2.0 * std::f64::consts::PI);

        let target = match state {
            HudState::Listening => self.audio_target(level, history),
            HudState::Transcribing | HudState::Translating => self.activity_target(),
            HudState::Translated => vec![Self::SETTLED; self.heights.len()],
            _ => vec![0.0; self.heights.len()],
        };

        if !self.animated {
            self.heights = target;
            return;
        }
        let rise = 1.0 - (-dt * Self::RISE).exp();
        let fall = 1.0 - (-dt * Self::FALL).exp();
        for index in 0..target.len() {
            let blend = if target[index] > self.heights[index] {
                rise
            } else {
                fall
            };
            self.heights[index] += (target[index] - self.heights[index]) * blend;
        }
    }

    /// The bar heights the microphone asks for.
    fn audio_target(&mut self, level: f64, history: &[f64]) -> Vec<f64> {
        let mut values: Vec<f64> = if history.is_empty() {
            vec![level]
        } else {
            history.to_vec()
        };
        if values.is_empty() {
            values.push(level);
        }
        let peak = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let gain = self.gain.update(peak);
        let scaled: Vec<f64> = values.iter().map(|v| f64::min(1.0, v * gain)).collect();
        let bars = resample(&scaled, self.heights.len());
        let floor = Self::FLOOR * self.organic();
        let count = bars.len();
        bars.iter()
            .enumerate()
            .map(|(index, value)| {
                let weight = 0.6 + 0.4 * index as f64 / f64::max(1.0, count.saturating_sub(1) as f64);
                f64::max(*value, floor * weight)
            })
            .collect()
    }

    /// A quiet travelling wave: the card is working, not listening.
    fn activity_target(&self) -> Vec<f64> {
        let count = self.heights.len();
        (0..count)
            .map(|index| {
                let position = index as f64 / f64::max(1.0, count.saturating_sub(1) as f64);
                let wave = 0.5 + 0.5 * (self.phase - position * 3.4).sin();
                0.10 + 0.34 * wave
            })
            .collect()
    }

    /// A slow, natural movement used as the floor of the live bars.
    fn organic(&self) -> f64 {
        0.5 + 0.5 * (self.phase * 0.37).sin()
    }
}

/// The radius a rounded rectangle uses: never more than half of the shorter side.
pub fn clamped_radius(radius: f64, width: f64, height: f64) -> f64 {
    f64::min(radius, f64::min(width / 2.0, height / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_keeps_the_card_fixed() {
        let metrics = HudMetrics::default();
        let content = HudContent::new(HudState::Listening);
        let measures = HudMeasures {
            status_width: 60.0,
            status_height: 12.0,
            language_width: 0.0,
        };
        let frame = hud_layout(&content, &measures, &metrics, 360.0, 128.0, 16.0);
        assert_eq!(frame.width, 360.0);
        assert_eq!(frame.height, 128.0);
        assert!(frame.has_wave());
    }

    #[test]
    fn a_short_card_grows_to_fit() {
        let metrics = HudMetrics::default();
        let content = HudContent::new(HudState::Ready);
        let measures = HudMeasures::default();
        let frame = hud_layout(&content, &measures, &metrics, 360.0, 10.0, 16.0);
        assert!(frame.height > 10.0);
        assert!(!frame.has_wave());
    }

    #[test]
    fn the_ticker_rolls() {
        let mut ticker = TextTicker::with_clock(HudMetrics::default(), || 0.0);
        assert!(ticker.set("hello", "", false, false));
        assert!(ticker.previous().is_some());
        assert!(!ticker.set("hello", "", false, false));
    }

    #[test]
    fn the_font_sizes_follow_the_configuration() {
        let (primary, status, secondary) = hud_font_sizes(0.0, 11.0);
        assert_eq!(primary, 11.0);
        assert!((status - 7.92).abs() < 1e-9);
        assert!((secondary - 9.46).abs() < 1e-9);
        assert_eq!(hud_font_sizes(20.0, 11.0).0, 20.0);
    }

    #[test]
    fn the_waveform_follows_the_microphone() {
        let mut waveform = Waveform::with_clock(HudMetrics::default(), || 0.0);
        waveform.update(HudState::Listening, 0.5, &[0.5, 0.2, 0.8], Some(0.05));
        assert!(waveform.heights().iter().any(|h| *h > 0.0));
    }
}
