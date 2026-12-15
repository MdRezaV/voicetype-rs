//! Provider registry + automatic fallback (adding a provider never touches the dispatcher).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use super::base::{CancelToken, STTError, STTResult, StreamSession, SttBackend};
use crate::config::{Config, SttConfig};
use crate::log::{get_logger, WarningCallback};

/// Everything a provider factory may need (a flattened view of `SttConfig`).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub language: String,
    pub timeout: f64,
    pub vosk_model_path: String,
    pub whisper_model: String,
    pub whisper_device: String,
    pub google_cloud_keyfile: String,
    /// The language of the ChatGPT backend; empty means the general one.
    pub chatgpt_language: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            language: "fa-IR".into(),
            timeout: 60.0,
            vosk_model_path: "/usr/share/vosk/vosk-model-fa-0.42".into(),
            whisper_model: "small".into(),
            whisper_device: "cpu".into(),
            google_cloud_keyfile: String::new(),
            chatgpt_language: String::new(),
        }
    }
}

impl Options {
    /// The options of a configuration.
    pub fn from_config(stt: &SttConfig) -> Options {
        Options {
            language: stt.language.clone(),
            timeout: stt.timeout_seconds,
            vosk_model_path: stt.vosk.model_path.clone(),
            whisper_model: stt.whisper.model.clone(),
            whisper_device: stt.whisper.device.clone(),
            google_cloud_keyfile: stt.google_cloud.keyfile.clone(),
            chatgpt_language: stt.chatgpt.language.clone(),
        }
    }
}

/// A factory of a provider.
pub type Factory = fn(&Options) -> Result<Arc<dyn SttBackend>, STTError>;

/// The registry of the providers.
///
/// The built-in providers are in it from the start — the original registers
/// them when its package is imported, and a daemon that has no provider
/// cannot start at all.
fn registry() -> &'static Mutex<BTreeMap<String, Factory>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<String, Factory>>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut map: BTreeMap<String, Factory> = BTreeMap::new();
        map.insert("google_free".to_string(), _google_free as Factory);
        map.insert("chatgpt".to_string(), _chatgpt as Factory);
        map.insert("gapgpt".to_string(), _gapgpt as Factory);
        map.insert("google_cloud".to_string(), _google_cloud as Factory);
        map.insert("vosk".to_string(), _vosk as Factory);
        map.insert("whisper".to_string(), _whisper as Factory);
        Mutex::new(map)
    })
}

/// Register a provider.
/// The callback that builds a backend.
pub type BackendFactory = Box<dyn Fn() -> Result<Arc<dyn SttBackend>, STTError> + Send + Sync>;

pub fn register(name: &str, factory: Factory) {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(name.to_string(), factory);
}

/// The names of the registered providers, sorted.
pub fn available() -> Vec<String> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect()
}

/// The default options.
pub fn default_options() -> Options {
    Options::default()
}

/// Build the provider called `name`.
pub fn create(name: &str, opts: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    let factory = registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(name)
        .copied();
    match factory {
        Some(factory) => factory(opts),
        None => Err(STTError::Unavailable(format!(
            "unknown STT provider '{name}' (available: {})",
            available().join(", ")
        ))),
    }
}

fn _google_free(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    Ok(Arc::new(super::google_free::GoogleFreeBackend::new(
        &o.language,
        o.timeout,
    )))
}

fn _chatgpt(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    // The language of the ChatGPT section wins; the general one is the
    // fallback.
    let language = if o.chatgpt_language.trim().is_empty() {
        o.language.clone()
    } else {
        o.chatgpt_language.clone()
    };
    Ok(Arc::new(super::chatgpt::ChatGptBackend::new(
        &language, o.timeout,
    )))
}

fn _gapgpt(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    Ok(Arc::new(super::gapgpt::GapGptBackend::new(o.timeout)))
}

fn _google_cloud(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    Ok(Arc::new(super::google_cloud::GoogleCloudBackend::new(
        &o.google_cloud_keyfile,
        &o.language,
    )))
}

fn _vosk(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    Ok(Arc::new(super::vosk_backend::VoskBackend::new(
        &o.vosk_model_path,
    )))
}

fn _whisper(o: &Options) -> Result<Arc<dyn SttBackend>, STTError> {
    Ok(Arc::new(super::whisper_backend::WhisperBackend::new(
        &o.whisper_model,
        &o.whisper_device,
        &o.language,
    )))
}

/// Register the built-in providers.
pub fn register_builtins() {
    register("google_free", _google_free);
    register("chatgpt", _chatgpt);
    register("gapgpt", _gapgpt);
    register("google_cloud", _google_cloud);
    register("vosk", _vosk);
    register("whisper", _whisper);
}

/// Wraps a primary backend; after `after` consecutive failures switches to a fallback.
///
/// `on_fallback(message)` is called once when the switch happens (overlay warning).
pub struct FallbackBackend {
    primary: Arc<dyn SttBackend>,
    fallback_factory: Mutex<Option<BackendFactory>>,
    fallback: Mutex<Option<Arc<dyn SttBackend>>>,
    pub after: i64,
    failures: Mutex<i64>,
    pub on_fallback: Option<WarningCallback>,
    using_fallback: std::sync::atomic::AtomicBool,
}

impl FallbackBackend {
    pub fn new(
        primary: Arc<dyn SttBackend>,
        fallback_factory: Option<BackendFactory>,
        after: i64,
        on_fallback: Option<WarningCallback>,
    ) -> FallbackBackend {
        FallbackBackend {
            primary,
            fallback_factory: Mutex::new(fallback_factory),
            fallback: Mutex::new(None),
            after,
            failures: Mutex::new(0),
            on_fallback,
            using_fallback: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The number of consecutive failures of the primary backend.
    pub fn failures(&self) -> i64 {
        *self.failures.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the fallback backend is in use.
    pub fn using_fallback(&self) -> bool {
        self.using_fallback
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn active(&self) -> Arc<dyn SttBackend> {
        if self.using_fallback() {
            if let Some(fallback) = self
                .fallback
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return fallback;
            }
        }
        Arc::clone(&self.primary)
    }

    /// Build the fallback backend; `false` when it is not available.
    fn switch(&self) -> bool {
        let factory = self
            .fallback_factory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(factory) = factory else {
            return false;
        };
        match factory() {
            Err(e) => {
                get_logger("stt.registry")
                    .warning(&format!("fallback provider unavailable: {}", e.detail()));
                false
            }
            Ok(fallback) => {
                let name = fallback.name().to_string();
                *self.fallback.lock().unwrap_or_else(|e| e.into_inner()) = Some(fallback);
                self.using_fallback
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                let message = format!(
                    "{} failed {}× — switched to {name}",
                    self.primary.name(),
                    self.failures()
                );
                get_logger("stt.registry").warning(&message);
                if let Some(callback) = &self.on_fallback {
                    callback(&message);
                }
                true
            }
        }
    }
}

impl SttBackend for FallbackBackend {
    fn name(&self) -> &str {
        self.primary.name()
    }

    fn streaming(&self) -> bool {
        self.active().streaming()
    }

    fn open_stream(&self) -> Option<Box<dyn StreamSession>> {
        self.active().open_stream()
    }

    fn transcribe(&self, pcm: &[u8], cancel: Option<&CancelToken>) -> Result<STTResult, STTError> {
        let backend = self.active();
        let is_primary = Arc::ptr_eq(&backend, &self.primary);
        match backend.transcribe(pcm, cancel) {
            Err(STTError::Cancelled(_)) | Err(STTError::Unintelligible(_)) => {
                // not a provider failure
                backend.transcribe(pcm, cancel)
            }
            Err(e) => {
                if is_primary {
                    let failures = {
                        let mut counter =
                            self.failures.lock().unwrap_or_else(|err| err.into_inner());
                        *counter += 1;
                        *counter
                    };
                    if failures >= self.after && self.switch() {
                        return self.active().transcribe(pcm, cancel);
                    }
                }
                Err(e)
            }
            Ok(result) => {
                if is_primary {
                    *self.failures.lock().unwrap_or_else(|e| e.into_inner()) = 0;
                }
                Ok(result)
            }
        }
    }

    fn close(&self) {
        self.primary.close();
        if let Some(fallback) = self
            .fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            fallback.close();
        }
    }
}

/// Build the backend of a configuration, with the automatic fallback.
pub fn build_backend(
    config: &Config,
    on_fallback: Option<WarningCallback>,
) -> Result<Arc<dyn SttBackend>, STTError> {
    let stt = &config.stt;
    let opts = Options::from_config(stt);
    let primary = create(&stt.provider, &opts)?;
    let fallback_provider = stt.fallback_provider.clone();
    if fallback_provider.is_empty() || fallback_provider == stt.provider {
        return Ok(primary);
    }
    let provider = fallback_provider.clone();
    let factory: Box<dyn Fn() -> Result<Arc<dyn SttBackend>, STTError> + Send + Sync> =
        Box::new(move || create(&provider, &opts));
    Ok(Arc::new(FallbackBackend::new(
        primary,
        Some(factory),
        stt.fallback_after,
        on_fallback,
    )))
}
