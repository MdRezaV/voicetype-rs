//! Dispatcher: the IDLE → LISTENING → TRANSCRIBING → TRANSLATING → INJECTING → IDLE state machine.
//!
//! All transitions happen under one lock and are logged.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::audio::{rms_level, SAMPLE_RATE, SAMPLE_WIDTH};
use crate::config::Config;
use crate::log::{default_log_dir, get_logger};
use crate::silence::{AdaptiveSilenceDetector, LevelAccumulator};
use crate::stt::base::{CancelToken, STTError, StreamSession, SttBackend};
use crate::stt::segmenting::SegmentedStream;

pub const ERROR_DISPLAY_SECONDS: f64 = 2.0;
pub const SUCCESS_DISPLAY_SECONDS: f64 = 1.2;

/// A translation stays on the card longer: the sentence has to be readable.
pub const SUCCESS_TRANSLATION_SECONDS: f64 = 2.2;

/// The states of the dispatcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Listening,
    Transcribing,
    Translating,
    Injecting,
}

impl State {
    pub fn value(&self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Listening => "listening",
            State::Transcribing => "transcribing",
            State::Translating => "translating",
            State::Injecting => "injecting",
        }
    }
}

/// The overlay the dispatcher talks to.
pub trait Overlay: Send + Sync {
    fn show_listening(&self);
    fn set_partial(&self, text: &str);
    fn set_audio_level(&self, level: f64);
    fn show_processing(&self);
    fn show_translating(&self, text: &str);
    fn show_error(&self, message: &str);
    fn show_warning(&self, message: &str);
    fn show_success(&self, text: &str, language: &str);
    fn hide(&self);
    /// Whether the overlay is the empty one (GTK is unavailable).
    fn is_null(&self) -> bool {
        false
    }
}

/// Does nothing; used when the overlay is disabled or GTK is unavailable.
#[derive(Debug, Default)]
pub struct NullOverlay;

impl Overlay for NullOverlay {
    fn show_listening(&self) {}
    fn set_partial(&self, _text: &str) {}
    fn set_audio_level(&self, _level: f64) {}
    fn show_processing(&self) {}
    fn show_translating(&self, _text: &str) {}
    fn show_error(&self, _message: &str) {}
    fn show_warning(&self, _message: &str) {}
    fn show_success(&self, _text: &str, _language: &str) {}
    fn hide(&self) {}
    fn is_null(&self) -> bool {
        true
    }
}

/// The injector of the dispatcher.
pub trait Injector: Send + Sync {
    /// Inject the text into the focused application.
    fn inject(&self, text: &str) -> Result<(), String>;
}

/// The audio source of the dispatcher.
pub trait AudioSource: Send + Sync {
    fn start(&self) -> Result<(), String>;
    fn stop(&self) -> Vec<u8>;
}

/// The media pauser of the dispatcher.
pub trait MediaControl: Send + Sync {
    fn pause(&self);
    fn resume(&self);
}

/// The notifier of the dispatcher.
pub trait Notifier: Send + Sync {
    fn error(&self, message: &str);
}

/// Everything that depends on the active Config; swapped atomically on reload.
pub struct Components {
    pub config: Config,
    pub backend: Arc<dyn SttBackend>,
    pub injector: Arc<dyn Injector>,
    pub pipeline: Arc<crate::postprocess::Pipeline>,
    pub translator: Option<Arc<dyn crate::translate::Translator>>,
    /// The transcript as it was spoken, before it is translated.
    pub source: Option<Arc<crate::postprocess::Pipeline>>,
}

/// The audio factory of the dispatcher.
pub type AudioFactory =
    Arc<dyn Fn(Arc<dyn Fn(Vec<u8>) + Send + Sync>) -> Arc<dyn AudioSource> + Send + Sync>;

/// The component factory of the dispatcher.
pub type BuildFactory = Arc<dyn Fn(&Config) -> Result<Components, String> + Send + Sync>;

/// The mutable state of the dispatcher.
struct Inner {
    state: State,
    session: u64,
    cancel: Option<CancelToken>,
    samples: usize,
    pending: Option<Components>,
    pending_overlay: Option<Arc<dyn Overlay>>,
}

/// The dispatcher.
pub struct Dispatcher {
    components: Mutex<Arc<Components>>,
    overlay: Mutex<Arc<dyn Overlay>>,
    inner: Mutex<Inner>,
    idle: Condvar,
    audio_factory: AudioFactory,
    build: Option<BuildFactory>,
    error_display_seconds: f64,
    success_display_seconds: f64,
    media: Option<Arc<dyn MediaControl>>,
    notifier: Option<Arc<dyn Notifier>>,
    silence: Mutex<AdaptiveSilenceDetector>,
    accumulator: Mutex<LevelAccumulator>,
    stream: Mutex<Option<Box<dyn StreamSession>>>,
    stream_queue: Mutex<Option<std::sync::mpsc::Sender<Vec<u8>>>>,
    audio_source: Mutex<Option<Arc<dyn AudioSource>>>,
}

impl Dispatcher {
    /// The dispatcher of a configuration.
    pub fn new(
        components: Components,
        audio_factory: AudioFactory,
        overlay: Arc<dyn Overlay>,
    ) -> Arc<Dispatcher> {
        Dispatcher::with_options(
            components,
            audio_factory,
            overlay,
            None,
            ERROR_DISPLAY_SECONDS,
            SUCCESS_DISPLAY_SECONDS,
            None,
            None,
        )
    }

    /// The dispatcher with every option.
    #[allow(clippy::too_many_arguments)]
    pub fn with_options(
        components: Components,
        audio_factory: AudioFactory,
        overlay: Arc<dyn Overlay>,
        build: Option<BuildFactory>,
        error_display_seconds: f64,
        success_display_seconds: f64,
        media: Option<Arc<dyn MediaControl>>,
        notifier: Option<Arc<dyn Notifier>>,
    ) -> Arc<Dispatcher> {
        let silence = AdaptiveSilenceDetector::new(components.config.stt.silence_threshold_seconds);
        let accumulator = LevelAccumulator::new((0.1 * SAMPLE_RATE as f64) as usize);
        Arc::new(Dispatcher {
            components: Mutex::new(Arc::new(components)),
            overlay: Mutex::new(overlay),
            inner: Mutex::new(Inner {
                state: State::Idle,
                session: 0,
                cancel: None,
                samples: 0,
                pending: None,
                pending_overlay: None,
            }),
            idle: Condvar::new(),
            audio_factory,
            build,
            error_display_seconds,
            success_display_seconds,
            media,
            notifier,
            silence: Mutex::new(silence),
            accumulator: Mutex::new(accumulator),
            stream: Mutex::new(None),
            stream_queue: Mutex::new(None),
            audio_source: Mutex::new(None),
        })
    }

    /// The state of the dispatcher.
    pub fn state(&self) -> State {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).state
    }

    /// The components in use.
    pub fn components(&self) -> Arc<Components> {
        Arc::clone(&self.components.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The overlay in use.
    pub fn overlay(&self) -> Arc<dyn Overlay> {
        Arc::clone(&self.overlay.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The status line of the dispatcher.
    pub fn status(&self) -> String {
        let state = self.state();
        let name = self.components().backend.name().to_string();
        format!("{} provider={}", state.value(), name)
    }

    /// Block until the current session fully finished.
    pub fn wait_idle(&self, timeout: f64) -> bool {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        while inner.state != State::Idle && Instant::now() < deadline {
            let (guard, _) = self
                .idle
                .wait_timeout(inner, Duration::from_millis(5))
                .unwrap_or_else(|e| e.into_inner());
            inner = guard;
        }
        inner.state == State::Idle
    }

    fn set_state(&self, new: State, why: &str) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        get_logger("dispatcher").info(&format!(
            "state {} -> {} ({why})",
            inner.state.value(),
            new.value()
        ));
        inner.state = new;
        self.idle.notify_all();
    }

    /// Toggle between listening and idle.
    pub fn toggle(self: &Arc<Self>) -> String {
        match self.state() {
            State::Idle => self.start(),
            State::Listening => self.stop(),
            other => {
                get_logger("dispatcher").info(&format!("toggle ignored while {}", other.value()));
                format!("busy {}", other.value())
            }
        }
    }

    /// Start listening.
    pub fn start(self: &Arc<Self>) -> String {
        let (config, session) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.state != State::Idle {
                return format!("busy {}", inner.state.value());
            }
            let components = Arc::clone(&self.components.lock().unwrap_or_else(|e| e.into_inner()));
            let config = components.config.clone();
            inner.session += 1;
            let session = inner.session;
            inner.cancel = Some(CancelToken::new());
            inner.samples = 0;
            (config, session)
        };
        *self.stream.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.stream_queue.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.silence.lock().unwrap_or_else(|e| e.into_inner()) =
            AdaptiveSilenceDetector::new(config.stt.silence_threshold_seconds);
        *self.accumulator.lock().unwrap_or_else(|e| e.into_inner()) =
            LevelAccumulator::new((0.1 * SAMPLE_RATE as f64) as usize);

        // LISTENING must be visible *before* the stream starts, otherwise the
        // first chunks would be dropped.
        self.set_state(State::Listening, "start");
        let dispatcher = Arc::clone(self);
        let audio = (self.audio_factory)(Arc::new(move |chunk| {
            dispatcher.on_chunk(session, chunk);
        }));
        if let Err(e) = audio.start() {
            *self.audio_source.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.abort_stream();
            self.show_error(session, &e, &e, true);
            return format!("error {e}");
        }
        *self.audio_source.lock().unwrap_or_else(|e| e.into_inner()) = Some(audio);
        self.overlay().show_listening();
        if config.audio.pause_media {
            if let Some(media) = &self.media {
                media.pause();
            }
        }
        "ok listening".into()
    }

    /// Finish listening and transcribe.
    pub fn stop(self: &Arc<Self>) -> String {
        let session = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.state != State::Listening {
                return format!("not listening ({})", inner.state.value());
            }
            inner.session
        };
        let audio = self
            .audio_source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let pcm = audio.map(|a| a.stop()).unwrap_or_default();
        self.release_media();
        self.set_state(State::Transcribing, "stop");
        self.overlay().show_processing();
        if self.components().config.audio.debug_save_audio {
            self.save_debug(&pcm);
        }
        let dispatcher = Arc::clone(self);
        std::thread::spawn(move || {
            dispatcher.transcribe_and_inject(session, pcm);
        });
        "ok transcribing".into()
    }

    /// Cancel the current session.
    pub fn cancel(self: &Arc<Self>) -> String {
        self.cancel_inner()
    }

    fn cancel_inner(&self) -> String {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.state == State::Idle {
                return "ok idle".into();
            }
            if inner.state == State::Injecting {
                return "busy injecting".into();
            }
            get_logger("dispatcher").info(&format!("cancel requested in {}", inner.state.value()));
            if let Some(cancel) = &inner.cancel {
                cancel.cancel();
            }
            inner.session += 1;
            inner.state = State::Idle;
            self.idle.notify_all();
        }
        *self.audio_source.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.abort_stream();
        self.release_media();
        self.overlay().hide();
        self.apply_pending();
        "ok cancelled".into()
    }

    /// Rebuild the components for `new_config`.
    pub fn reload_config(
        self: &Arc<Self>,
        new_config: &Config,
        overlay: Option<Arc<dyn Overlay>>,
    ) -> Result<String, String> {
        let Some(build) = &self.build else {
            return Ok("error reload unsupported".into());
        };
        let components = build(new_config)?;
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.pending = Some(components);
            if let Some(overlay) = overlay {
                let stale = inner.pending_overlay.replace(overlay);
                if let Some(stale) = stale {
                    drop(stale);
                }
            }
        }
        if self.state() == State::Idle {
            self.apply_pending();
            return Ok("ok reloaded".into());
        }
        Ok("ok reload queued".into())
    }

    fn apply_pending(&self) {
        let pending = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.state != State::Idle {
                return;
            }
            inner.pending.take()
        };
        if let Some(pending) = pending {
            let old = {
                let mut guard = self.components.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *guard, Arc::new(pending))
            };
            old.backend.close();
            get_logger("dispatcher").info("configuration applied");
        }
        let overlay = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.pending_overlay.take()
        };
        if let Some(overlay) = overlay {
            let old = {
                let mut guard = self.overlay.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *guard, overlay)
            };
            drop(old);
            get_logger("dispatcher").info("overlay replaced");
        }
    }

    /// The audio chunk handler (runs on the audio thread).
    fn on_chunk(self: &Arc<Self>, session: u64, chunk: Vec<u8>) {
        {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session != inner.session || inner.state != State::Listening {
                return;
            }
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.samples += chunk.len() / SAMPLE_WIDTH;
        }
        let level = rms_level(&chunk);
        self.overlay().set_audio_level(f64::min(1.0, level * 4.0));
        if let Some(sender) = self
            .stream_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = sender.send(chunk.clone());
        }
        let mut stop_reason: Option<&str> = None;
        let ticks = {
            let mut accumulator = self.accumulator.lock().unwrap_or_else(|e| e.into_inner());
            accumulator.add(level, chunk.len() / SAMPLE_WIDTH)
        };
        for tick in ticks {
            let mut silence = self.silence.lock().unwrap_or_else(|e| e.into_inner());
            let was_armed = silence.armed;
            if silence.feed(tick) {
                stop_reason = Some("silence");
                get_logger("dispatcher").info(&format!(
                    "auto-stop (silence): the room is at {:.5}, the threshold was {:.5}",
                    silence.floor, silence.threshold
                ));
            } else if !was_armed && silence.armed {
                get_logger("dispatcher").info(&format!(
                    "the detector heard speech: the room is at {:.5}, the threshold is {:.5}",
                    silence.floor, silence.threshold
                ));
            }
        }
        let max_samples =
            (self.components().config.audio.max_buffer_seconds * SAMPLE_RATE as f64) as usize;
        let samples = self.inner.lock().unwrap_or_else(|e| e.into_inner()).samples;
        if samples >= max_samples {
            get_logger("dispatcher").info("auto-stop (max recording length reached)");
            stop_reason = Some("max length");
        }
        if stop_reason.is_some() {
            let dispatcher = Arc::clone(self);
            std::thread::spawn(move || {
                dispatcher.stop();
            });
        }
    }

    /// The microphone vanished mid-recording.
    pub fn on_audio_error(self: &Arc<Self>, session: u64, message: &str) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session != inner.session || inner.state != State::Listening {
                return;
            }
            if let Some(cancel) = &inner.cancel {
                cancel.cancel();
            }
            inner.state = State::Idle;
            self.idle.notify_all();
        }
        *self.audio_source.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.abort_stream();
        self.release_media();
        self.show_error(session, message, message, true);
    }

    fn abort_stream(&self) {
        if let Some(sender) = self
            .stream_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = sender.send(Vec::new());
        }
        if let Some(mut stream) = self.stream.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stream.abort();
        }
    }

    fn release_media(&self) {
        if let Some(media) = &self.media {
            media.resume();
        }
    }

    /// Surface a non-fatal warning in the overlay.
    pub fn warn(&self, message: &str) {
        self.overlay().show_warning(message);
    }

    fn save_debug(&self, pcm: &[u8]) {
        let path = default_log_dir().join("last.wav");
        if let Err(e) = crate::audio::save_wav(&path, pcm, SAMPLE_RATE) {
            get_logger("dispatcher").error(&format!("could not save debug audio: {e}"));
        }
    }

    /// Report a failure in the overlay and — unless it is quiet — on the desktop.
    fn show_error(self: &Arc<Self>, session: u64, message: &str, detail: &str, notify: bool) {
        get_logger("dispatcher").warning(&format!("error: {detail}"));
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session != inner.session {
                return;
            }
            inner.state = State::Idle;
            self.idle.notify_all();
        }
        self.release_media();
        self.overlay().show_error(message);
        if notify {
            if let Some(notifier) = &self.notifier {
                if self.components().config.notify_errors {
                    notifier.error(message);
                }
            }
        }
        self.apply_pending();

        let overlay = self.overlay();
        let delay = self.error_display_seconds;
        let dispatcher = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(delay));
            let guard = dispatcher.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.state == State::Idle {
                drop(guard);
                overlay.hide();
            }
        });
    }

    /// Confirm the injection, then hide the overlay again after a short delay.
    fn show_success(self: &Arc<Self>, session: u64, text: &str) {
        let language = self
            .components()
            .translator
            .as_ref()
            .map(|t| t.label())
            .unwrap_or_default();
        {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session != inner.session {
                return;
            }
        }
        self.overlay().show_success(text, &language);
        let overlay = self.overlay();
        let delay = if language.is_empty() {
            self.success_display_seconds
        } else {
            SUCCESS_TRANSLATION_SECONDS
        };
        let dispatcher = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(delay));
            let guard = dispatcher.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.state == State::Idle {
                drop(guard);
                overlay.hide();
            }
        });
    }

    /// The transcript as it was spoken, before it is translated.
    fn source_text(&self, text: &str) -> String {
        let components = self.components();
        let Some(source) = &components.source else {
            return text.to_string();
        };
        match source.apply(text) {
            Ok(result) => {
                if result.trim().is_empty() {
                    String::new()
                } else {
                    result
                }
            }
            Err(e) => {
                get_logger("dispatcher").error(&format!("the source pipeline failed: {e}"));
                text.to_string()
            }
        }
    }

    /// The transcription and the injection (runs on the worker thread).
    fn transcribe_and_inject(self: &Arc<Self>, session: u64, pcm: Vec<u8>) {
        let components = self.components();
        let cancel = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel
            .clone();
        let result = match self.run_stt(&pcm, cancel.as_ref()) {
            Err(STTError::Cancelled(_)) => {
                get_logger("dispatcher").info("transcription cancelled");
                return;
            }
            Err(e) => {
                if session == self.current_session() {
                    self.show_error(session, e.user_message(), e.detail(), e.notify());
                }
                return;
            }
            Ok(result) => result,
        };
        if session != self.current_session() {
            return;
        }
        if components.translator.is_some() {
            let source = self.source_text(&result.text);
            {
                let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if session != inner.session {
                    return;
                }
                inner.state = State::Translating;
                self.idle.notify_all();
            }
            get_logger("dispatcher").info("state -> translating (stt done)");
            self.overlay().show_translating(&source);
        }
        let text = match components.pipeline.apply(&result.text) {
            Ok(text) => text,
            Err(e) => {
                if session == self.current_session() {
                    self.show_error(session, &format!("Error: {e}"), &e, true);
                }
                return;
            }
        };
        if text.trim().is_empty() {
            if session == self.current_session() {
                self.show_error(
                    session,
                    STTError::Unintelligible(String::new()).user_message(),
                    "empty after post-processing",
                    false,
                );
            }
            return;
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session != inner.session {
                return;
            }
            inner.state = State::Injecting;
            self.idle.notify_all();
        }
        get_logger("dispatcher").info("state -> injecting (stt done)");
        // hide first so focus/paint can't interfere with the paste
        self.overlay().hide();
        if let Err(e) = components.injector.inject(&text) {
            if session == self.current_session() {
                self.show_error(session, &format!("Error: {e}"), &e, true);
            }
            return;
        }
        self.show_success(session, &text);
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if session == inner.session {
                inner.state = State::Idle;
                self.idle.notify_all();
            }
        }
        self.apply_pending();
    }

    fn current_session(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).session
    }

    /// The transcription of the recorded audio.
    fn run_stt(
        &self,
        pcm: &[u8],
        cancel: Option<&CancelToken>,
    ) -> Result<crate::stt::base::STTResult, STTError> {
        let stream = self.stream.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut stream) = stream {
            return stream.finish();
        }
        if pcm.is_empty() {
            return Err(STTError::Unintelligible("no audio captured".into()));
        }
        self.components().backend.transcribe(pcm, cancel)
    }

    /// Open the streaming session of the backend, if it has one.
    pub fn open_stream(self: &Arc<Self>) {
        let components = self.components();
        let config = components.config.clone();
        let backend = components.backend.clone();
        let session = self.current_session();
        let show_partial = config.overlay.show_partial_text;
        let overlay = self.overlay();
        let dispatcher = Arc::clone(self);

        let native = if backend.streaming() {
            backend.open_stream()
        } else {
            None
        };
        let stream: Option<Box<dyn StreamSession>> = match native {
            Some(stream) => Some(stream),
            None if config.stt.streaming => {
                let cancel = self
                    .inner
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .cancel
                    .clone();
                let mut segmented = SegmentedStream::with_options(
                    backend.clone(),
                    config.stt.stream_interim_seconds,
                    config.stt.stream_pause_seconds,
                    config.stt.stream_max_segment_seconds,
                    cancel,
                );
                let overlay = overlay.clone();
                segmented.on_update(Arc::new(move |text: &str| {
                    if show_partial && dispatcher.current_session() == session {
                        overlay.set_partial(text);
                    }
                }));
                Some(Box::new(segmented))
            }
            None => None,
        };
        let Some(stream) = stream else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::channel::<Vec<u8>>();
        *self.stream.lock().unwrap_or_else(|e| e.into_inner()) = Some(stream);
        *self.stream_queue.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);
        let dispatcher = Arc::clone(self);
        std::thread::spawn(move || {
            let mut last = String::new();
            while let Ok(chunk) = receiver.recv() {
                if chunk.is_empty() {
                    break;
                }
                let text = match dispatcher
                    .stream
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
                {
                    Some(stream) => match stream.feed(&chunk) {
                        Ok(text) => text,
                        Err(e) => {
                            get_logger("dispatcher").error(&format!("stream feed failed: {e}"));
                            break;
                        }
                    },
                    None => break,
                };
                if show_partial && text != last && dispatcher.current_session() == session {
                    last = text.clone();
                    dispatcher.overlay().set_partial(&text);
                }
            }
        });
    }

    /// Stop the dispatcher.
    pub fn shutdown(self: &Arc<Self>) {
        self.cancel_inner();
        self.wait_idle(2.0);
        self.components().backend.close();
        if let Some(translator) = &self.components().translator {
            translator.close();
        }
        let pending = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending_overlay
            .take();
        drop(pending);
    }
}

impl Default for crate::stt::base::STTResult {
    fn default() -> Self {
        crate::stt::base::STTResult::final_text("")
    }
}
