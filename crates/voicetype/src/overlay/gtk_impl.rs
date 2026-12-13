//! The GTK4 layer-shell overlay.
//!
//! The window is a layer-shell surface: it never takes focus and the clicks
//! pass through it, so the desktop keeps working while the card is up.
//!
//! GTK runs in a thread of its own — the daemon is not a GUI application — and
//! every call of the dispatcher is marshalled onto the GTK thread with
//! `glib::idle_add`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::config::OverlayConfig;
use crate::overlay::logic;
use crate::ui::animations::FadeEnvelope;
use crate::ui::hud::{
    self, HudContent, HudFrame, HudMeasures, HudMetrics, HudState, TextTicker, Waveform,
};
use crate::ui::theme::{self, Palette, Rgba};

/// How far the status label's letters are spread out, in em.
const LETTER_SPACING: f64 = 0.09;

/// Draws the texts of the card.
///
/// The texts are laid out by Pango, so a Persian or Arabic sentence is shaped
/// and joined the way it should be — a Cairo "toy" text API would draw the
/// letters one by one.
pub struct TextPainter {
    context: pango::Context,
    /// The family every text of the card is drawn with.
    family: String,
    /// The size of the main text.
    font_size: f64,
    /// The size of the status label.
    status_font_size: f64,
    /// The size of the text below the main text.
    secondary_font_size: f64,
}

impl TextPainter {
    fn new(family: &str, font_size: f64) -> TextPainter {
        let font_map = pangocairo::FontMap::default();
        let context = pango::Context::new();
        // The Cairo font map is the one that knows how to draw on a Cairo
        // context; a plain Pango context would not.
        context.set_font_map(Some(&font_map));
        let (primary, status, secondary) = hud::hud_font_sizes(font_size, 11.0);
        TextPainter {
            context,
            family: family.to_string(),
            font_size: primary,
            status_font_size: status,
            secondary_font_size: secondary,
        }
    }

    /// The Pango font description of the configured font.
    ///
    /// A part that is not known is left out of the description, so Pango
    /// falls back to the system's own font for it.
    fn description(&self, size: f64, medium: bool) -> pango::FontDescription {
        let mut description = pango::FontDescription::new();
        if !self.family.is_empty() {
            description.set_family(&self.family);
        }
        if size > 0.0 {
            description.set_size((size * pango::SCALE as f64) as i32);
        }
        if medium {
            description.set_weight(pango::Weight::Medium);
        }
        description
    }

    /// A layout for `text` at `size` points.
    fn layout(&self, text: &str, size: f64) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        layout.set_font_description(Some(&self.description(size, false)));
        layout.set_text(text);
        layout
    }

    /// A layout for the status label: a little bolder, a little wider.
    ///
    /// The label is set in small caps with open letter spacing, which is
    /// what makes it read as a label and not as a headline.
    fn status_layout(&self, text: &str) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        layout.set_font_description(Some(&self.description(self.status_font_size, true)));
        layout.set_text(text);
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrInt::new_letter_spacing(
            (LETTER_SPACING * 1024.0) as i32,
        ));
        layout.set_attributes(Some(&attributes));
        layout
    }

    /// A layout that wraps inside the card.
    ///
    /// The layout is *not* limited to a number of lines and it does not
    /// ellipsize: the card's text box is a window that the text rolls
    /// through, so the text is free to be longer than the box.
    fn wrapped_layout(&self, text: &str, size: f64, width: f64) -> pango::Layout {
        let layout = pango::Layout::new(&self.context);
        layout.set_font_description(Some(&self.description(size, false)));
        layout.set_text(text);
        layout.set_width((width * pango::SCALE as f64) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        // The paragraph's direction follows its own text.
        layout.set_auto_dir(true);
        // Pango's LEFT means the *start* of the paragraph when the layout's
        // direction is automatic, and the direction follows the text: a
        // Persian paragraph starts at its right edge, an English one at its
        // left.
        layout.set_alignment(pango::Alignment::Left);
        layout
    }

    /// The size of a layout, in pixels.
    fn extent(&self, layout: &pango::Layout) -> (f64, f64) {
        let (width, height) = layout.pixel_size();
        (width as f64, height as f64)
    }

    /// The height of one line of the card's main text.
    ///
    /// It is measured once: the font does not change while the overlay is
    /// alive, and the card only needs it to know how much room its text box
    /// has to keep.
    fn line_height(&self) -> f64 {
        let layout = self.layout("Ag", self.font_size);
        self.extent(&layout).1
    }

    /// Draw one Pango layout with its own opacity.
    fn show(
        &self,
        cr: &cairo::Context,
        layout: &pango::Layout,
        x: f64,
        y: f64,
        color: [f64; 4],
        alpha: f64,
    ) {
        if alpha <= 0.01 {
            return;
        }
        cr.set_source_rgba(color[0], color[1], color[2], color[3] * alpha);
        cr.move_to(x, y);
        pangocairo::functions::show_layout(cr, layout);
    }
}

/// The state the card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    Idle,
    Listening,
    Transcribing,
    Translating,
    Translated,
    Done,
    Ready,
    Error,
    Notice,
}

impl CardState {
    fn to_hud(self) -> HudState {
        match self {
            CardState::Idle => HudState::Ready,
            CardState::Listening => HudState::Listening,
            CardState::Transcribing => HudState::Transcribing,
            CardState::Translating => HudState::Translating,
            CardState::Translated => HudState::Translated,
            CardState::Done => HudState::Done,
            CardState::Ready => HudState::Ready,
            CardState::Error => HudState::Error,
            CardState::Notice => HudState::Notice,
        }
    }
}

/// The state the GTK thread and the daemon share.
#[derive(Debug)]
struct Shared {
    cfg: OverlayConfig,
    palette: Palette,
    state: Mutex<CardState>,
    primary: Mutex<String>,
    secondary: Mutex<String>,
    language: Mutex<String>,
    level: Mutex<f64>,
    history: Mutex<Vec<f64>>,
    visible: AtomicBool,
}

impl Shared {
    fn content(&self) -> HudContent {
        let mut content = HudContent::new(
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .to_hud(),
        );
        content.primary = self
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        content.secondary = self
            .secondary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        content.language = self
            .language
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        content
    }
}

/// The overlay window.
pub struct Overlay {
    shared: Arc<Shared>,
    loop_: Option<glib::MainLoop>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.close();
    }
}

impl Overlay {
    /// Build the overlay; `None` when GTK is unavailable.
    pub fn new(cfg: &OverlayConfig) -> Option<Arc<Overlay>> {
        let (ready_tx, ready_rx) = channel::<bool>();
        let palette = theme::style_palette(
            &theme::resolve_palette(&cfg.theme, None),
            &cfg.accent,
            cfg.opacity,
        );
        let shared = Arc::new(Shared {
            cfg: cfg.clone(),
            palette,
            state: Mutex::new(CardState::Idle),
            primary: Mutex::new(String::new()),
            secondary: Mutex::new(String::new()),
            language: Mutex::new(String::new()),
            level: Mutex::new(0.0),
            history: Mutex::new(Vec::new()),
            visible: AtomicBool::new(false),
        });
        let loop_ = glib::MainLoop::new(None, false);
        let thread_loop = loop_.clone();
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            // The GTK thread runs the main loop until the daemon stops, so the
            // "ready" answer is sent as soon as the card is on screen.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_gtk_loop(thread_shared, ready_tx, thread_loop);
            }));
        });
        match ready_rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(true) => Some(Arc::new(Overlay {
                shared,
                loop_: Some(loop_),
                thread: Mutex::new(Some(thread)),
            })),
            _ => None,
        }
    }

    /// Ask the GTK thread to redraw.
    ///
    /// `idle_add_once` (not `idle_add_local_once`) is the thread-safe variant:
    /// the dispatcher calls the overlay from its own threads.
    fn post(&self) {
        glib::idle_add_once(|| {});
    }

    pub fn show_listening(&self) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Listening;
        }
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn set_partial(&self, text: &str) {
        *self
            .shared
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = text.to_string();
        self.post();
    }

    pub fn set_audio_level(&self, level: f64) {
        *self.shared.level.lock().unwrap_or_else(|e| e.into_inner()) = level;
        let mut history = self
            .shared
            .history
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        history.push(level);
        if history.len() > 64 {
            history.remove(0);
        }
        self.post();
    }

    pub fn show_processing(&self) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Transcribing;
        }
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn show_translating(&self, text: &str) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Translating;
        }
        *self
            .shared
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = text.to_string();
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn show_error(&self, message: &str) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Error;
        }
        *self
            .shared
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = message.to_string();
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn show_warning(&self, message: &str) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Notice;
        }
        *self
            .shared
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = message.to_string();
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn show_success(&self, text: &str, language: &str) {
        {
            *self.shared.state.lock().unwrap_or_else(|e| e.into_inner()) = CardState::Done;
        }
        *self
            .shared
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = text.to_string();
        *self
            .shared
            .language
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = language.to_string();
        self.shared.visible.store(true, Ordering::SeqCst);
        self.post();
    }

    pub fn hide(&self) {
        self.shared.visible.store(false, Ordering::SeqCst);
        self.post();
    }

    /// Close the overlay and stop the GTK thread.
    pub fn close(&self) {
        self.shared.visible.store(false, Ordering::SeqCst);
        if let Some(loop_) = &self.loop_ {
            loop_.quit();
        }
        // The GTK thread owns the window, so it has to be gone before the
        // process leaves: otherwise GTK is torn down while it still draws.
        if let Some(handle) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
    }
}

/// The state of the GTK thread.
struct GtkState {
    shared: Arc<Shared>,
    painter: TextPainter,
    ticker: TextTicker,
    waveform: Waveform,
    metrics: HudMetrics,
    /// The frame of the last tick: the drawing follows it.
    frame: HudFrame,
    /// The texts the ticker already knows about.
    shown: (String, String),
    /// The show/hide fade of the whole card.
    fade: FadeEnvelope,
    /// Whether the card was on screen at the last tick.
    on_screen: bool,
    line_height: f64,
    last: Instant,
    window: gtk4::Window,
}

impl GtkState {
    /// The width the card's texts may use.
    ///
    /// The card's own width decides it — not the maximum — so a right-to-left
    /// text ends at the right edge of the card it is actually drawn in, and
    /// every text is wrapped inside the same fixed box.
    fn available_width(&self) -> f64 {
        let width = self.shared.cfg.width as f64;
        let width = if width <= 0.0 { 360.0 } else { width };
        f64::max(40.0, width - self.metrics.padding_x * 2.0)
    }
}

/// Run the GTK main loop; returns false when GTK is unavailable.
fn run_gtk_loop(
    shared: Arc<Shared>,
    ready: std::sync::mpsc::Sender<bool>,
    loop_: glib::MainLoop,
) -> bool {
    if !gtk4::init().is_ok() {
        crate::log::get_logger("overlay").error("gtk could not be initialised");
        return false;
    }
    crate::log::get_logger("overlay").info("gtk initialised");

    let window = gtk4::Window::new();
    window.set_decorated(false);
    window.set_resizable(false);

    // GTK gives every window the "background" style class, which paints the
    // theme's opaque window colour across the whole surface.
    window.remove_css_class("background");
    window.add_css_class("mic-osd-window");
    install_transparency_css();

    // The layer-shell protocol: the card floats above everything and never
    // takes the focus.
    if gtk4_layer_shell::is_supported() {
        window.init_layer_shell();
        window.set_namespace(Some("voicetype"));
        window.set_layer(Layer::Overlay);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(-1);

        let anchors = logic::resolve_anchors(
            &shared.cfg.position,
            &shared.cfg.anchor_horizontal,
            shared.cfg.offset_x,
            shared.cfg.offset_y,
        );
        for (name, edge) in [
            ("top", Edge::Top),
            ("bottom", Edge::Bottom),
            ("left", Edge::Left),
            ("right", Edge::Right),
        ] {
            window.set_anchor(edge, anchors.edges.iter().any(|e| e == name));
            if let Some(margin) = anchors.margins.get(name) {
                window.set_margin(edge, *margin as i32);
            }
        }
    } else {
        crate::log::get_logger("overlay")
            .warning("the compositor does not support wlr-layer-shell");
    }

    let metrics = HudMetrics::default();
    let surface_margin = metrics.surface_margin;
    let width = shared.cfg.width as f64 + surface_margin * 2.0;
    let height = shared.cfg.height as f64 + surface_margin * 2.0;
    window.set_default_size(width as i32, height as i32);
    window.set_size_request(width as i32, height as i32);

    let area = gtk4::DrawingArea::new();
    area.set_content_width(width as i32);
    area.set_content_height(height as i32);
    window.set_child(Some(&area));

    let painter = TextPainter::new(&shared.cfg.font, shared.cfg.font_size);
    let line_height = painter.line_height();
    // The state lives on the GTK thread only: the Pango context and the
    // window are not `Send`, so the `Arc` is not shared between threads.
    #[allow(clippy::arc_with_non_send_sync)]
    let state = Arc::new(Mutex::new(GtkState {
        shared: Arc::clone(&shared),
        painter,
        ticker: TextTicker::new(metrics),
        waveform: Waveform::new(metrics),
        metrics,
        frame: HudFrame {
            width: shared.cfg.width as f64,
            height: shared.cfg.height as f64,
            status_y: 0.0,
            status_height: 0.0,
            dot_center: (0.0, 0.0),
            label_x: 0.0,
            label_y: 0.0,
            language: (0.0, 0.0, 0.0, 0.0),
            text_box: (0.0, 0.0, 0.0, 0.0),
            wave: (0.0, 0.0, 0.0, 0.0),
        },
        shown: (String::new(), String::new()),
        fade: FadeEnvelope::new(shared.cfg.fade_ms),
        on_screen: false,
        line_height,
        last: Instant::now(),
        window: window.clone(),
    }));
    let draw_state = Arc::clone(&state);
    area.set_draw_func(move |_area, cr, width, height| {
        draw(&draw_state, cr, width as f64, height as f64);
    });

    let tick_state = Arc::clone(&state);
    window.add_tick_callback(move |_widget, _clock| {
        tick(&tick_state);
        glib::ControlFlow::Continue
    });

    window.present();
    let _ = ready.send(true);
    crate::log::get_logger("overlay").info("the card is on screen");
    loop_.run();
    true
}

/// The transparency rule that keeps the surface of the card invisible.
///
/// Without it GTK paints its own window colour over the whole surface and
/// the card would sit on an opaque rectangle.
fn install_transparency_css() {
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(
        "window.mic-osd-window, .mic-osd-window {\
         background-color: transparent;\
         background-image: none;\
         box-shadow: none;\
         }",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Advance the animations by one frame.
fn tick(state: &Arc<Mutex<GtkState>>) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let dt = now.duration_since(guard.last).as_secs_f64().min(0.1);
    guard.last = now;
    let content = guard.shared.content();
    let level = *guard.shared.level.lock().unwrap_or_else(|e| e.into_inner());
    let history = guard
        .shared
        .history
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    guard
        .waveform
        .update(content.state, level, &history, Some(dt));

    // A text that is replaced rolls out of the box while its successor rolls
    // in; the ticker owns that movement.
    let (primary, secondary) = (content.primary.clone(), content.secondary.clone());
    if guard.shown != (primary.clone(), secondary.clone()) {
        guard.shown = (primary.clone(), secondary.clone());
        guard.ticker.set(&primary, &secondary, false, false);
    }
    guard.ticker.advance(dt);

    // The status row is measured: Pango is the only one who knows the font.
    let label = if content.label.is_empty() {
        hud::state_label(content.state).to_string()
    } else {
        content.label.clone()
    };
    let mut measures = HudMeasures::default();
    if !label.is_empty() {
        let layout = guard.painter.status_layout(&label);
        let (width, height) = guard.painter.extent(&layout);
        measures.status_width = width;
        measures.status_height = height;
    }
    if !content.language.is_empty() {
        let layout = guard.painter.status_layout(&content.language);
        measures.language_width = guard.painter.extent(&layout).0;
    }

    let card_width = guard.shared.cfg.width as f64;
    let card_height = guard.shared.cfg.height as f64;
    guard.frame = hud::hud_layout(
        &content,
        &measures,
        &guard.metrics,
        card_width,
        card_height,
        guard.line_height,
    );

    // The surface follows the card: the size the card needs is handed to the
    // window, which grows towards it.
    let margin = guard.metrics.surface_margin;
    let target_width = (guard.frame.width + margin * 2.0).round() as i32;
    let target_height = (guard.frame.height + margin * 2.0).round() as i32;
    if guard.window.width() != target_width || guard.window.height() != target_height {
        guard.window.set_size_request(target_width, target_height);
    }

    // The card is only on screen while there is something to say.
    // The window stays mapped: a layer surface that is unmapped is not
    // mapped again by every compositor, so the card would never come back.
    // Its contents decide whether there is anything to see.
    let visible = guard.shared.visible.load(Ordering::SeqCst);
    if visible != guard.on_screen {
        guard.on_screen = visible;
        // The card fades in and out; the envelope carries the movement.
        guard.fade.set_target(if visible { 1.0 } else { 0.0 });
    }
    guard.fade.tick(crate::clock::monotonic());
    if visible {
        if let Some(child) = guard.window.child() {
            if let Some(area) = child.downcast_ref::<gtk4::DrawingArea>() {
                area.queue_draw();
            }
        }
    } else if let Some(child) = guard.window.child() {
        if let Some(area) = child.downcast_ref::<gtk4::DrawingArea>() {
            area.queue_draw();
        }
    }
    if visible {
        if let Some(child) = guard.window.child() {
            if let Some(area) = child.downcast_ref::<gtk4::DrawingArea>() {
                area.queue_draw();
            }
        }
    }
}

/// Draw the card.
fn draw(state: &Arc<Mutex<GtkState>>, cr: &cairo::Context, width: f64, height: f64) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let shared = Arc::clone(&guard.shared);
    let content = shared.content();
    let palette = shared.palette;
    let metrics = guard.metrics;
    let alpha = guard.fade.value();
    if alpha <= 0.01 {
        return;
    }

    let margin = metrics.surface_margin;
    let frame = guard.frame;
    // The card: a soft shadow, the body and a hairline border.
    draw_card(
        cr,
        margin,
        margin,
        frame.width,
        frame.height,
        metrics.radius,
        &palette,
        1.0,
    );

    // The status row: the dot and its label.
    let color = hud::hud_color(&palette, content.state);
    cr.set_source_rgba(color[0], color[1], color[2], 0.95);
    cr.arc(
        margin + frame.dot_center.0,
        margin + frame.dot_center.1,
        metrics.dot_radius,
        0.0,
        std::f64::consts::TAU,
    );
    cr.fill().ok();

    let label = if content.label.is_empty() {
        hud::state_label(content.state).to_string()
    } else {
        content.label.clone()
    };
    if !label.is_empty() {
        let layout = guard.painter.status_layout(&label);
        guard.painter.show(
            cr,
            &layout,
            margin + frame.label_x,
            margin + frame.label_y,
            color,
            0.9,
        );
    }

    // The chip that names the language of the translation.
    if !content.language.is_empty() {
        let (x, y, w, h) = frame.language;
        if w > 0.0 {
            rounded_rect(cr, margin + x, margin + y, w, h, h / 2.0);
            let surface = hud::inner_surface(&palette);
            cr.set_source_rgba(surface[0], surface[1], surface[2], surface[3]);
            cr.fill().ok();
            let layout = guard.painter.status_layout(&content.language);
            guard.painter.show(
                cr,
                &layout,
                margin + x + metrics.language_padding,
                margin + y + metrics.language_padding_y,
                palette.text_dim.as_array(),
                0.95,
            );
        }
    }

    // The text box: the text that rolls through it.
    draw_texts(&mut guard, cr, &content, &palette, margin, &frame);

    // The waveform.
    if frame.has_wave() {
        let heights = guard.waveform.heights().to_vec();
        draw_waveform(
            cr,
            (
                margin + frame.wave.0,
                margin + frame.wave.1,
                frame.wave.2,
                frame.wave.3,
            ),
            &heights,
            palette.accent.as_array(),
            &metrics,
            1.0,
        );
    }
    let _ = (width, height);

    cr.pop_group_to_source().ok();
    cr.paint_with_alpha(alpha).ok();
}

/// Draw the card's text box: the text that rolls through it.
///
/// The box is a window of a fixed size.  What does not fit in it is clipped
/// away, and the box scrolls to the newest line — so a sentence that grows
/// rolls instead of pushing the card around.
fn draw_texts(
    guard: &mut GtkState,
    cr: &cairo::Context,
    content: &HudContent,
    palette: &Palette,
    margin: f64,
    frame: &HudFrame,
) {
    let (box_x, box_y, box_w, box_h) = frame.text_box;
    if box_w <= 0.0 || box_h <= 0.0 {
        return;
    }
    let roll = guard.ticker.progress();

    cr.save().ok();
    cr.rectangle(margin + box_x, margin + box_y, box_w, box_h);
    cr.clip();

    if let Some(previous) = guard.ticker.previous() {
        if roll < 1.0 {
            let y = margin + box_y - guard.ticker.roll() * roll - guard.ticker.previous_scroll();
            draw_document(
                guard,
                cr,
                palette,
                margin + box_x,
                y,
                &previous.0,
                &previous.1,
                1.0 - roll,
            );
        }
    }

    let (primary, secondary) = guard.ticker.current();
    let y = margin + box_y - guard.ticker.scroll() + guard.ticker.roll() * (1.0 - roll);
    let height = draw_document(
        guard,
        cr,
        palette,
        margin + box_x,
        y,
        primary,
        secondary,
        roll,
    );
    cr.restore().ok();

    // How much of the document does not fit into the box: the box scrolls by
    // that much, so the newest line is the one that stays in sight.
    guard.ticker.set_overflow(height - box_h);
    let _ = content;
}

/// Draw one document: the main text and the one below it.
///
/// Returns the height the document takes.
#[allow(clippy::too_many_arguments)]
fn draw_document(
    guard: &GtkState,
    cr: &cairo::Context,
    palette: &Palette,
    x: f64,
    y: f64,
    primary: &str,
    secondary: &str,
    alpha: f64,
) -> f64 {
    let width = guard.available_width();
    let mut height = 0.0;
    if !primary.is_empty() {
        let layout = guard
            .painter
            .wrapped_layout(primary, guard.painter.font_size, width);
        guard
            .painter
            .show(cr, &layout, x, y, palette.text.as_array(), alpha);
        height = guard.painter.extent(&layout).1;
    }
    if !secondary.is_empty() {
        // The source sits below the main text — but when it is the only text
        // on the card it starts at the top of the box, the way the main text
        // always does.
        let gap = if primary.is_empty() {
            0.0
        } else {
            guard.metrics.text_gap
        };
        let layout =
            guard
                .painter
                .wrapped_layout(secondary, guard.painter.secondary_font_size, width);
        guard.painter.show(
            cr,
            &layout,
            x,
            y + height + gap,
            palette.text_dim.as_array(),
            alpha,
        );
        height += gap + guard.painter.extent(&layout).1;
    }
    height
}

/// Paint the card: a soft shadow, the body, and a hairline border.
#[allow(clippy::too_many_arguments)]
fn draw_card(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
    palette: &Palette,
    opacity: f64,
) {
    // The shadow is three stacked shapes: each one a little wider and a
    // little fainter than the last, which reads as a soft blur without a
    // single blurred surface.
    for (spread, alpha) in [(8.0, 0.08), (5.0, 0.10), (2.5, 0.12)] {
        rounded_rect(
            cr,
            x - spread,
            y - spread * 0.5 + 3.0,
            width + spread * 2.0,
            height + spread,
            radius + spread,
        );
        cr.set_source_rgba(0.0, 0.0, 0.0, alpha * opacity);
        cr.fill().ok();
    }

    rounded_rect(cr, x, y, width, height, radius);
    let background = palette.background.as_array();
    cr.set_source_rgba(background[0], background[1], background[2], background[3]);
    cr.fill_preserve().ok();
    let border = palette.border.as_array();
    cr.set_source_rgba(border[0], border[1], border[2], border[3]);
    cr.set_line_width(1.0);
    cr.stroke().ok();
}

/// Paint the bars of the waveform.
#[allow(clippy::too_many_arguments)]
fn draw_waveform(
    cr: &cairo::Context,
    rect: (f64, f64, f64, f64),
    heights: &[f64],
    color: [f64; 4],
    metrics: &HudMetrics,
    opacity: f64,
) {
    let (x, y, width, height) = rect;
    if height <= 0.0 || heights.is_empty() {
        return;
    }
    let count = heights.len();
    let bar_width = metrics.wave_bar_width;
    let gap = metrics.wave_gap_x;
    let total = count as f64 * bar_width + (count as f64 - 1.0) * gap;
    let start = x + (width - total) / 2.0;
    let center = y + height / 2.0;

    for (index, value) in heights.iter().enumerate() {
        let level = value.clamp(0.0, 1.0);
        let bar_height = f64::max(metrics.wave_min_height, level * height);
        let bar_x = start + index as f64 * (bar_width + gap);
        rounded_rect(
            cr,
            bar_x,
            center - bar_height / 2.0,
            bar_width,
            bar_height,
            bar_width / 2.0,
        );
        cr.set_source_rgba(
            color[0],
            color[1],
            color[2],
            opacity * (0.55 + 0.45 * level),
        );
        cr.fill().ok();
    }
}

/// Append a rounded rectangle to the current Cairo path.
///
/// The radius is clamped so it can never exceed half of the shorter side,
/// which would otherwise draw a self-intersecting path.
pub fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = f64::min(radius, f64::min(width / 2.0, height / 2.0));
    if radius <= 0.0 {
        cr.rectangle(x, y, width, height);
        return;
    }
    cr.new_sub_path();
    cr.arc(
        x + width - radius,
        y + radius,
        radius,
        -std::f64::consts::FRAC_PI_2,
        0.0,
    );
    cr.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        std::f64::consts::FRAC_PI_2,
    );
    cr.arc(
        x + radius,
        y + height - radius,
        radius,
        std::f64::consts::FRAC_PI_2,
        std::f64::consts::PI,
    );
    cr.arc(
        x + radius,
        y + radius,
        radius,
        std::f64::consts::PI,
        3.0 * std::f64::consts::FRAC_PI_2,
    );
    cr.close_path();
}

/// The frame of the card (kept for the tests).
pub fn frame_of(content: &HudContent, measures: &HudMeasures, width: f64, height: f64) -> HudFrame {
    hud::hud_layout(
        content,
        measures,
        &HudMetrics::default(),
        width,
        height,
        16.0,
    )
}

/// The colour of a palette entry (kept for the tests).
pub fn colour_of(palette: &Palette, state: HudState) -> Rgba {
    let colour = hud::hud_color(palette, state);
    Rgba::new(colour[0], colour[1], colour[2], colour[3])
}
