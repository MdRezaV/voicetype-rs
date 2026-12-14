//! The GTK4 layer-shell overlay.
//!
//! The window is a layer-shell surface: it never takes focus and the clicks
//! pass through it, so the desktop keeps working while the card is up.
//!
//! GTK runs in a thread of its own — the daemon is not a GUI application — and
//! every call of the dispatcher is marshalled onto the GTK thread with
//! `glib::idle_add`.

use std::cell::RefCell;
use std::rc::Rc;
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
use crate::ui::sounds;
use crate::ui::theme::{self, Palette, Rgba};
use crate::ui::transcript::{TranscriptAnimator, TranscriptConfig};

/// How far the status label's letters are spread out, in em.
const LETTER_SPACING: f64 = 0.09;

/// How many polls the mouse has to stay on the other screen before the card
/// follows it (four hundred milliseconds each).
const POLLS_TO_WAIT: u32 = 3;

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

/// The mode the card shows.
///
/// The mode is what the dispatcher asks for: it carries the text of the card
/// and the language of the translation, and it decides what the card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    /// The name of the mode ("listening", "success", …).
    pub name: String,
    /// The text the card leads with.
    pub text: String,
    /// The language of the translation, when it is known.
    pub language: String,
}

impl Mode {
    fn new(name: &str) -> Mode {
        Mode {
            name: name.to_string(),
            text: String::new(),
            language: String::new(),
        }
    }
}

/// The state the GTK thread and the daemon share.
#[derive(Debug)]
struct Shared {
    cfg: OverlayConfig,
    palette: Mutex<Palette>,
    /// The mode the card shows.
    mode: Mutex<Mode>,
    /// The partial transcript of the live preview.
    partial: Mutex<String>,
    level: Mutex<f64>,
    history: Mutex<Vec<f64>>,
}

impl Shared {
    /// The palette the card is painted with.
    fn palette(&self) -> Palette {
        *self.palette.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Replace the palette — the theme file was edited.
    fn set_palette(&self, palette: Palette) {
        *self.palette.lock().unwrap_or_else(|e| e.into_inner()) = palette;
    }

    /// The mode the card should show.
    fn mode(&self) -> Mode {
        self.mode.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Ask the card for another mode.
    fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(|e| e.into_inner()) = mode;
    }

    /// The partial transcript of the live preview.
    fn partial(&self) -> String {
        self.partial
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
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
            palette: Mutex::new(palette),
            mode: Mutex::new(Mode::new("hidden")),
            partial: Mutex::new(String::new()),
            level: Mutex::new(0.0),
            history: Mutex::new(Vec::new()),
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
        self.shared.set_mode(Mode::new("listening"));
        self.post();
    }

    pub fn set_partial(&self, text: &str) {
        *self
            .shared
            .partial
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
        self.shared.set_mode(Mode::new("processing"));
        self.post();
    }

    pub fn show_translating(&self, text: &str) {
        let mut mode = Mode::new("translating");
        mode.text = text.to_string();
        self.shared.set_mode(mode);
        self.post();
    }

    pub fn show_error(&self, message: &str) {
        let mut mode = Mode::new("error");
        mode.text = message.to_string();
        self.shared.set_mode(mode);
        self.post();
    }

    pub fn show_warning(&self, message: &str) {
        let mut mode = Mode::new("warning");
        mode.text = message.to_string();
        self.shared.set_mode(mode);
        self.post();
    }

    pub fn show_success(&self, text: &str, language: &str) {
        let mut mode = Mode::new("success");
        mode.text = text.to_string();
        mode.language = language.to_string();
        self.shared.set_mode(mode);
        self.post();
    }

    pub fn hide(&self) {
        self.shared.set_mode(Mode::new("hidden"));
        self.post();
    }

    /// Close the overlay and stop the GTK thread.
    pub fn close(&self) {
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
    /// The word-by-word animation of the live preview.
    animator: TranscriptAnimator,
    /// Whether the live preview is shown at all.
    transcript_enabled: bool,
    metrics: HudMetrics,
    /// The frame of the last tick: the drawing follows it.
    frame: HudFrame,
    /// The mode the card is in.
    mode: String,
    /// The state the card shows.
    state: HudState,
    /// The source text: the transcript before the translation.
    source: String,
    /// The language of the translation.
    language: String,
    /// The text the live preview shows.
    live_text: String,
    /// The opacity of every word of the live preview.
    word_alphas: Vec<f64>,
    /// The partial transcript the animator already knows about.
    last_partial: String,
    /// The show/hide fade of the whole card.
    fade: FadeEnvelope,
    /// Watches the theme file, so an edit applies without a restart.
    watcher: Option<theme::ThemeWatcher>,
    line_height: f64,
    last: Instant,
    window: gtk4::Window,
    /// The surface the input region was set on.
    ///
    /// A new surface comes with a new input region, so the clicks have to be
    /// let through again.
    click_through: Option<gtk4::gdk::Surface>,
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
    let animator = TranscriptAnimator::new(TranscriptConfig::from_overlay_config(&shared.cfg));
    let transcript_enabled = animator.config.enabled && shared.cfg.show_partial_text;
    // The state lives on the GTK thread only: the Pango context and the
    // window are not `Send`, so the `Arc` is not shared between threads.
    #[allow(clippy::arc_with_non_send_sync)]
    let state = Arc::new(Mutex::new(GtkState {
        shared: Arc::clone(&shared),
        painter,
        ticker: TextTicker::new(metrics),
        waveform: Waveform::new(metrics),
        animator,
        transcript_enabled,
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
        mode: "hidden".to_string(),
        state: HudState::Ready,
        source: String::new(),
        language: String::new(),
        live_text: String::new(),
        word_alphas: Vec::new(),
        last_partial: String::new(),
        fade: FadeEnvelope::new(shared.cfg.fade_ms),
        watcher: theme_file(&shared.cfg.theme).map(|path| theme::ThemeWatcher::new(&path)),
        line_height,
        last: Instant::now(),
        window: window.clone(),
        click_through: None,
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
    make_click_through(&window);
    if shared.cfg.follow_mouse {
        follow_the_mouse(&window, &state);
    }
    let _ = ready.send(true);
    crate::log::get_logger("overlay").info("the card is on screen");
    loop_.run();
    true
}

/// The screens of the desktop, as GDK knows them.
fn screens() -> Vec<logic::Screen> {
    let Some(display) = gtk4::gdk::Display::default() else {
        return Vec::new();
    };
    let model = display.monitors();
    (0..model.n_items())
        .filter_map(|i| model.item(i))
        .filter_map(|m| m.downcast::<gtk4::gdk::Monitor>().ok())
        .map(|m| {
            let g = m.geometry();
            logic::Screen {
                name: m.connector().unwrap_or_default().to_string(),
                x: g.x(),
                y: g.y(),
                width: g.width(),
                height: g.height(),
            }
        })
        .collect()
}

/// The monitor of the given name, as GDK knows it.
fn monitor_named(name: &str) -> Option<gtk4::gdk::Monitor> {
    let display = gtk4::gdk::Display::default()?;
    let model = display.monitors();
    (0..model.n_items())
        .filter_map(|i| model.item(i))
        .filter_map(|m| m.downcast::<gtk4::gdk::Monitor>().ok())
        .find(|m| m.connector().as_deref() == Some(name))
}

/// Move the card to the monitor the mouse is on.
///
/// GDK cannot see the pointer on Wayland: the card is click-through, so it
/// never gets the pointer, and GDK has no way to ask where the pointer is.
/// The compositor does know, and a small script of ours tells the daemon where
/// the mouse is (`crates/voicetype/src/pointer.rs`).  The position is in the
/// logical pixels of the desktop — the same space the monitors of GDK are in.
///
/// The card goes to the screen of the mouse at once when it comes up.  Later it
/// only moves when the mouse stays on the other screen for a moment, so that a
/// quick look over to the other monitor does not make it jump.
fn follow_the_mouse(window: &gtk4::Window, state: &Arc<Mutex<GtkState>>) {
    let Some(watch) = crate::pointer::PointerWatch::new() else {
        crate::log::get_logger("overlay").warning(
            "the compositor does not say where the mouse is: the card stays on this monitor",
        );
        return;
    };
    crate::log::get_logger("overlay").info("the card follows the mouse");

    let window = window.clone();
    let state = Arc::clone(state);
    let follow = Rc::new(RefCell::new(logic::Follow::new()));
    let follow_timer = Rc::clone(&follow);
    glib::timeout_add_local(std::time::Duration::from_millis(400), move || {
        // Only while the card is on screen.
        let hidden = {
            let guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.mode == "hidden"
        };
        if hidden {
            // The next time the card comes up it is placed again.
            follow_timer.borrow_mut().hidden();
            return glib::ControlFlow::Continue;
        }
        let Some((x, y)) = watch.position() else {
            return glib::ControlFlow::Continue;
        };
        let screens = screens();
        let Some(screen) = logic::screen_at(&screens, x, y).map(|s| s.to_string()) else {
            return glib::ControlFlow::Continue;
        };
        let Some(screen) = follow_timer.borrow_mut().update(&screen, POLLS_TO_WAIT) else {
            return glib::ControlFlow::Continue;
        };
        let Some(monitor) = monitor_named(&screen) else {
            return glib::ControlFlow::Continue;
        };
        gtk4_layer_shell::LayerShell::set_monitor(&window, Some(&monitor));
        crate::log::get_logger("overlay").info(&format!("the card moved to {screen}"));
        glib::ControlFlow::Continue
    });
}

/// Let the clicks through the card.
///
/// The surface of the window covers the whole area the card is drawn in, and
/// a layer surface that is not told otherwise swallows every click of that
/// area — the window under the card could not be clicked.  An empty input
/// region says: no part of this surface takes the pointer.
///
/// The region is set again whenever the surface is (re)created, because the
/// compositor may hand out a new one.
fn make_click_through(window: &gtk4::Window) {
    let Some(native) = window.native() else {
        return;
    };
    let Some(surface) = native.surface() else {
        return;
    };
    // An empty region: the surface takes no pointer at all.
    let region = gtk4::cairo::Region::create();
    surface.set_input_region(Some(&region));
    crate::log::get_logger("overlay").info("the card lets the clicks through");
}

/// The theme file to watch, or `None` when the theme is a palette name.
///
/// Only a file can change under the user's hands, so a palette name has
/// nothing to watch.
fn theme_file(name: &str) -> Option<std::path::PathBuf> {
    let key = name.trim();
    if key.is_empty() {
        return None;
    }
    let candidate = crate::config::expanduser(std::path::Path::new(key));
    // The suffix test matches the theme resolver, so the watcher watches
    // exactly the file the palette is read from.
    if candidate.extension().map(|e| e == "css").unwrap_or(false) && candidate.is_file() {
        return Some(candidate);
    }
    None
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

    // A new mode means a new card: the state, the texts and the cue.
    let mode = guard.shared.mode();
    if mode.name != guard.mode {
        apply_mode(&mut guard, &mode);
    }

    let content = content_of(&guard);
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

    // The live preview: the words of the partial transcript fade in one by
    // one while the user talks.
    sync_live_text(&mut guard);

    // A text that is replaced rolls out of the box while its successor rolls
    // in; the ticker owns that movement.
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

    guard.fade.tick(crate::clock::monotonic());

    // An edited theme file is picked up without a restart.
    let mut reloaded = false;
    if let Some(watcher) = guard.watcher.as_mut() {
        if watcher.check_now() {
            reloaded = true;
        }
    }
    if reloaded {
        let palette = theme::style_palette(
            &theme::resolve_palette(&guard.shared.cfg.theme, None),
            &guard.shared.cfg.accent,
            guard.shared.cfg.opacity,
        );
        guard.shared.set_palette(palette);
    }

    // The window stays mapped: a layer surface that is unmapped is not
    // mapped again by every compositor, so the card would never come back.
    // Its contents decide whether there is anything to see.
    if let Some(child) = guard.window.child() {
        if let Some(area) = child.downcast_ref::<gtk4::DrawingArea>() {
            area.queue_draw();
        }
    }

    // The card grows and shrinks, and a new surface comes with a new input
    // region — so the clicks have to be let through again every time the
    // surface changes.
    let surface = guard.window.native().and_then(|native| native.surface());
    if let Some(surface) = surface {
        let changed = guard
            .click_through
            .as_ref()
            .map(|known| known != &surface)
            .unwrap_or(true);
        if changed {
            // An empty region: the surface takes no pointer at all.
            let region = gtk4::cairo::Region::create();
            surface.set_input_region(Some(&region));
            guard.click_through = Some(surface);
        }
    }
}

/// What the card shows right now.
fn content_of(guard: &GtkState) -> HudContent {
    let (primary, secondary) = guard.ticker.current();
    let mut content = HudContent::new(guard.state);
    content.primary = primary.clone();
    content.secondary = secondary.clone();
    content.language = guard.language.clone();
    content
}

/// Switch the card to another mode.
///
/// The mode carries the state, the texts and the cue of the change: it is
/// the same contract the original's `_apply` has.
fn apply_mode(guard: &mut GtkState, mode: &Mode) {
    let previous = guard.mode.clone();
    guard.mode = mode.name.clone();
    // A card that was hidden comes back with its new label right away: the
    // fade-in is enough of a transition.
    let instant = previous == "hidden";

    match mode.name.as_str() {
        "listening" => {
            guard.state = HudState::Listening;
            guard.language.clear();
            guard.source.clear();
            guard.waveform.reset();
            // A new recording starts from an empty card.
            guard.animator.clear();
            guard.live_text.clear();
            guard.last_partial.clear();
            guard.ticker.reset();
        }
        "processing" => {
            // The partial stays on the card: it is what was heard so far.
            guard.state = HudState::Transcribing;
        }
        "translating" => {
            // The source rolls into the box; the translation rolls in over it.
            guard.state = HudState::Translating;
            guard.source = mode.text.clone();
            guard.ticker.set("", &guard.source, instant, false);
        }
        "success" => {
            guard.state = if mode.language.is_empty() {
                HudState::Done
            } else {
                HudState::Translated
            };
            guard.language = mode.language.clone();
            guard.ticker.set(&mode.text, &guard.source, instant, false);
        }
        "error" => {
            guard.state = HudState::Error;
            guard.ticker.set(&mode.text, "", instant, false);
        }
        "warning" => {
            guard.state = HudState::Notice;
            guard.ticker.set(&mode.text, "", instant, false);
        }
        _ => {
            // hidden
            guard.state = HudState::Ready;
            guard.animator.clear();
            guard.live_text.clear();
            guard.last_partial.clear();
            guard.ticker.reset();
        }
    }

    // The cue that belongs to the change.
    if let Some(cue) = logic::mode_sound(&previous, &mode.name) {
        sounds::SoundPlayer::new(guard.shared.cfg.sounds).play(&cue);
    }

    // The card fades in and out.
    guard
        .fade
        .set_target(if mode.name == "hidden" { 0.0 } else { 1.0 });
}

/// Keep the card's live text in step with the animator.
///
/// The animator owns the word window and the idle timeout: it knows when a
/// word was corrected and when the speaker stopped.  The card only shows
/// what the animator says.
fn sync_live_text(guard: &mut GtkState) {
    if !guard.transcript_enabled
        || !matches!(guard.state, HudState::Listening | HudState::Transcribing)
    {
        guard.word_alphas.clear();
        return;
    }
    let partial = guard.shared.partial();
    if partial != guard.last_partial {
        guard.last_partial = partial.clone();
        guard.animator.set_text(&partial);
    }
    let frame = guard.animator.frame();
    let words = frame.current_words.join(" ");
    // The opacity of every word of the live preview: the words are drawn as
    // one paragraph by Pango, so each of them gets its own opacity through
    // a foreground attribute.
    guard.word_alphas = frame
        .words
        .iter()
        .filter(|word| word.source == "current")
        .map(|word| word.alpha)
        .collect();
    if words == guard.live_text {
        return;
    }
    guard.live_text = words.clone();
    if words.is_empty() {
        guard.ticker.set("", "", true, true);
    } else {
        // The live preview grows in place: it rolls with the words, and
        // rolling it away would make it unreadable.
        guard.ticker.set(&words, "", true, true);
    }
}

/// Draw the card.
fn draw(state: &Arc<Mutex<GtkState>>, cr: &cairo::Context, width: f64, height: f64) {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let shared = Arc::clone(&guard.shared);
    let content = content_of(&guard);
    let palette = shared.palette();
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
        let mut layout = guard
            .painter
            .wrapped_layout(primary, guard.painter.font_size, width);
        // The words of the live preview fade in one by one.
        apply_word_alphas(&mut layout, primary, &guard.word_alphas, palette, alpha);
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

/// Fade the words of the live preview in one by one.
///
/// The words are laid out by Pango as one paragraph — so they wrap and
/// reorder the way the language wants — and each of them gets its own
/// opacity through a foreground attribute.  The opacity of the document (the
/// roll that carries the text in or out) multiplies into it, so a word that
/// is rolling away fades with the rest of the text.
fn apply_word_alphas(
    layout: &mut pango::Layout,
    text: &str,
    alphas: &[f64],
    palette: &Palette,
    alpha: f64,
) {
    if alphas.len() < 2 {
        return;
    }
    let words = crate::unicode::py_split(text);
    if words.len() != alphas.len() {
        return;
    }
    let attributes = pango::AttrList::new();
    let mut offset = 0u32;
    for (word, word_alpha) in words.iter().zip(alphas.iter()) {
        let start = offset;
        offset += word.len() as u32;
        let end = offset;
        offset += 1; // the space between the words
        let faded = word_alpha.clamp(0.0, 1.0) * alpha.clamp(0.0, 1.0);
        if faded >= 0.995 {
            continue;
        }
        // The word fades into the card: the colour of the text is mixed with
        // the colour of the surface, the way a translucent word would look.
        let text = palette.text;
        let surface = palette.background;
        let mix = |a: f64, b: f64| a * faded + b * (1.0 - faded);
        let mut attribute = pango::AttrColor::new_foreground(
            (mix(text.r, surface.r).clamp(0.0, 1.0) * 65535.0) as u16,
            (mix(text.g, surface.g).clamp(0.0, 1.0) * 65535.0) as u16,
            (mix(text.b, surface.b).clamp(0.0, 1.0) * 65535.0) as u16,
        );
        attribute.set_start_index(start);
        attribute.set_end_index(end);
        attributes.insert(attribute);
    }
    layout.set_attributes(Some(&attributes));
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
