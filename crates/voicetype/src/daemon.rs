//! The long-running daemon: wires config, STT, injector, overlay, control socket and signals.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::config::{Config, ConfigError, ConfigManager, OverlayConfig};
use crate::control::ControlServer;
use crate::dispatcher::{Components, Dispatcher, Injector, Overlay};
use crate::injector::{InjectionError, TextInjector};
use crate::log::{get_logger, setup_logging};
use crate::media::MediaPauser;
use crate::notify::Notifier;
use crate::overlay::create_overlay;
use crate::postprocess::Pipeline;
use crate::stt::registry::build_backend;
use crate::translate::build_translator;

/// The daemon.
///
/// The state the control socket can change — the configuration, the
/// dispatcher, the overlay — sits behind a lock, so a command of the socket
/// can reload the configuration while the daemon runs.
pub struct Daemon {
    state: Arc<Mutex<DaemonState>>,
    pub control: ControlServer,
    stop: Arc<AtomicBool>,
}

/// The parts of the daemon a command of the control socket may change.
pub struct DaemonState {
    pub manager: ConfigManager,
    pub dispatcher: Arc<Dispatcher>,
    overlay_cfg: OverlayConfig,
    log_level: String,
}

/// Keeps the daemon alive when no injection tool is installed.
struct BrokenInjector {
    reason: String,
}

impl Injector for BrokenInjector {
    fn inject(&self, _text: &str) -> Result<(), String> {
        Err(self.reason.clone())
    }
}

/// The injector of the components.
struct ConfigInjector {
    injector: TextInjector,
}

impl Injector for ConfigInjector {
    fn inject(&self, text: &str) -> Result<(), String> {
        self.injector.inject(text).map_err(|e: InjectionError| e.0)
    }
}

/// The media control of the dispatcher.
struct DispatcherMedia {
    pauser: MediaPauser,
}

impl crate::dispatcher::MediaControl for DispatcherMedia {
    fn pause(&self) {
        self.pauser.pause();
    }
    fn resume(&self) {
        self.pauser.resume();
    }
}

/// The notifier of the dispatcher.
struct DispatcherNotifier {
    notifier: Notifier,
}

impl crate::dispatcher::Notifier for DispatcherNotifier {
    fn error(&self, message: &str) {
        self.notifier.error(message);
    }
}

/// The callback the components use to report a warning.
pub type WarningTarget = Arc<dyn Fn(&str) + Send + Sync>;

/// Build the components of a configuration.
pub fn build_components(
    cfg: &Config,
    on_warning: Option<WarningTarget>,
) -> Result<Components, String> {
    // The proxy first: providers and model downloads must already see it.
    crate::network::configure(&cfg.network.proxy, &cfg.network.no_proxy)
        .map_err(|e| e.to_string())?;
    let backend =
        build_backend(cfg, on_warning.clone()).map_err(|e| e.user_message().to_string())?;
    let injector: Arc<dyn Injector> = match TextInjector::new(cfg.injector.clone()) {
        Ok(injector) => Arc::new(ConfigInjector { injector }),
        Err(e) => {
            get_logger("daemon").error(&format!("{e}"));
            Arc::new(BrokenInjector { reason: e.0 })
        }
    };
    let translator = build_translator(
        &cfg.translate,
        &crate::network::proxy_url(&cfg.network.proxy).unwrap_or_default(),
        on_warning,
    )
    .map_err(|e| e.0)?;
    // The post-processing runs before the translation: the card shows the
    // source while the translation is being made.
    let post = Pipeline::new(cfg.postprocess.clone()).map_err(|e| e.0)?;
    let pipeline = Arc::new(post.clone());
    let source = Arc::new(post);
    Ok(Components {
        config: cfg.clone(),
        backend,
        injector,
        pipeline,
        translator,
        source: Some(source),
    })
}

impl Daemon {
    /// The daemon of a configuration file.
    pub fn new(config_path: Option<&std::path::Path>) -> Result<Daemon, ConfigError> {
        let manager = ConfigManager::new(config_path)?;
        let cfg = manager.get();
        setup_logging(&cfg.log_level, None);
        let overlay = create_overlay(&cfg.overlay);
        let overlay_cfg = cfg.overlay.clone();
        let log_level = cfg.log_level.clone();
        let warning_target: WarningTarget = Arc::new(|_message: &str| {});
        let components = build_components(&cfg, Some(warning_target)).map_err(ConfigError)?;
        let audio_cfg = cfg.audio.clone();
        let audio_factory: crate::dispatcher::AudioFactory =
            Arc::new(move |on_chunk: Arc<dyn Fn(Vec<u8>) + Send + Sync>| {
                let audio_cfg = audio_cfg.clone();
                Arc::new(crate::audio::AudioSourceAdapter::new(
                    move |chunk: Vec<u8>| on_chunk(chunk),
                    &audio_cfg.device,
                    &audio_cfg.backend,
                    audio_cfg.blocksize as usize,
                    audio_cfg.max_buffer_seconds,
                ))
            });
        // The dispatcher rebuilds its components when the configuration
        // changes: the factory is what makes a reload work.
        let build_target: crate::dispatcher::BuildFactory = {
            let warning_target: WarningTarget = Arc::new(|_message: &str| {});
            Arc::new(move |cfg: &Config| {
                build_components(cfg, Some(Arc::clone(&warning_target))).map_err(|e| e.to_string())
            })
        };
        let dispatcher = Dispatcher::with_options(
            components,
            audio_factory,
            overlay,
            Some(build_target),
            crate::dispatcher::ERROR_DISPLAY_SECONDS,
            crate::dispatcher::SUCCESS_DISPLAY_SECONDS,
            Some(Arc::new(DispatcherMedia {
                pauser: MediaPauser::new(),
            })),
            Some(Arc::new(DispatcherNotifier {
                notifier: Notifier::new(),
            })),
        );
        let state = Arc::new(Mutex::new(DaemonState {
            manager,
            dispatcher,
            overlay_cfg,
            log_level,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let handler_state = Arc::clone(&state);
        let handler_stop = Arc::clone(&stop);
        let control =
            ControlServer::new(move |cmd| handle_command(&handler_state, &handler_stop, cmd));
        Ok(Daemon {
            state,
            control,
            stop,
        })
    }

    /// The overlay the daemon is currently using.
    pub fn overlay(&self) -> Arc<dyn Overlay> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dispatcher
            .overlay()
    }

    /// Handle a command of the control socket.
    pub fn handle_command(&mut self, cmd: &str) -> String {
        let stop = Arc::clone(&self.stop);
        let state = Arc::clone(&self.state);
        handle_command(&state, &stop, cmd)
    }

    /// Run the daemon until it is stopped.
    pub fn run(&mut self) -> i32 {
        let cfg = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .manager
            .get();
        if cfg.stt.provider == "google_free" {
            get_logger("daemon").warning(
                "privacy: provider 'google_free' sends your audio to Google servers. \
                 Use provider = \"vosk\" or \"whisper\" for fully offline operation.",
            );
        }
        if cfg.stt.provider == "chatgpt" {
            get_logger("daemon").warning(
                "privacy: provider 'chatgpt' sends your audio to ChatGPT. \
                 Use provider = \"vosk\" or \"whisper\" for fully offline operation.",
            );
        }
        if cfg.stt.provider == "gapgpt" {
            get_logger("daemon").warning(
                "privacy: provider 'gapgpt' sends your audio to gapGPT. \
                 Use provider = \"vosk\" or \"whisper\" for fully offline operation.",
            );
        }
        if let Err(e) = self.control.start() {
            get_logger("daemon").error(&format!("cannot start the control socket: {e}"));
            return 1;
        }
        install_signal_handlers(Arc::clone(&self.stop));
        get_logger("daemon").info(&format!(
            "voicetype {} ready (provider={})",
            crate::VERSION,
            cfg.stt.provider
        ));
        while !self.stop.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        self.shutdown();
        0
    }

    /// Stop the daemon.
    pub fn shutdown(&mut self) {
        get_logger("daemon").info("shutting down");
        self.control.stop();
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .dispatcher
            .shutdown();
    }
}

impl DaemonState {
    /// `profile` → list; `profile next` → cycle; `profile <name>` → switch.
    pub fn profile_command(&mut self, arg: &str) -> String {
        if arg.is_empty() {
            let names = crate::config::list_profiles(Some(self.manager.path()));
            return format!(
                "ok profile={} available={}",
                self.manager.profile().unwrap_or_else(|| "default".into()),
                if names.is_empty() {
                    "-".to_string()
                } else {
                    names.join(",")
                }
            );
        }
        let target = if arg == "next" {
            match self.manager.next_profile() {
                Ok(name) => name,
                Err(e) => return format!("error {e}"),
            }
        } else if arg == "default" {
            None
        } else {
            Some(arg.to_string())
        };
        let cfg = match self.manager.set_profile(target.as_deref()) {
            Ok(cfg) => cfg,
            Err(e) => {
                get_logger("daemon").error(&format!("profile switch failed: {e}"));
                return format!("error {e}");
            }
        };
        let result = self.apply_config(&cfg);
        self.after_config(&cfg);
        get_logger("daemon").info(&format!(
            "profile -> {}",
            target.clone().unwrap_or_else(|| "default".into())
        ));
        format!(
            "{result} profile={}",
            target.unwrap_or_else(|| "default".into())
        )
    }

    /// Re-read the configuration file and apply it.
    pub fn reload(&mut self) -> String {
        let cfg = match self.manager.reload() {
            Ok(cfg) => cfg,
            Err(e) => {
                get_logger("daemon").error(&format!("reload failed: {e}"));
                return format!("error {e}");
            }
        };
        let result = self.apply_config(&cfg);
        self.after_config(&cfg);
        get_logger("daemon").info("configuration reloaded");
        result
    }

    /// Hand a new configuration to the dispatcher.
    fn apply_config(&mut self, cfg: &Config) -> String {
        let previous = self.overlay_cfg.clone();
        let overlay = self.new_overlay(cfg);
        let result = match self.dispatcher.reload_config(cfg, overlay.clone()) {
            Ok(result) => result,
            Err(e) => {
                self.discard_overlay(overlay, previous);
                get_logger("daemon").error(&format!("reload failed: {e}"));
                return format!("error {e}");
            }
        };
        if result.starts_with("error") {
            self.discard_overlay(overlay, previous);
        }
        result
    }

    fn discard_overlay(&mut self, overlay: Option<Arc<dyn Overlay>>, previous: OverlayConfig) {
        drop(overlay);
        self.overlay_cfg = previous;
    }

    /// An overlay for the new configuration; `None` when the current one fits.
    fn new_overlay(&mut self, cfg: &Config) -> Option<Arc<dyn Overlay>> {
        if cfg.overlay == self.overlay_cfg {
            return None;
        }
        let overlay = create_overlay(&cfg.overlay);
        self.overlay_cfg = cfg.overlay.clone();
        Some(overlay)
    }

    /// Apply the parts of the configuration the dispatcher does not own.
    fn after_config(&mut self, cfg: &Config) {
        if cfg.log_level != self.log_level {
            self.log_level = cfg.log_level.clone();
            setup_logging(&cfg.log_level, None);
        }
    }
}

/// The command handler of the control socket.
///
/// The commands are the ones the original answers: `toggle`, `start`,
/// `stop`, `cancel`, `status`, `reload`, `profile` and `quit`.
fn handle_command(state: &Arc<Mutex<DaemonState>>, stop: &Arc<AtomicBool>, cmd: &str) -> String {
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let dispatcher = Arc::clone(&guard.dispatcher);
    match cmd {
        "toggle" => dispatcher.toggle(),
        "start" => dispatcher.start(),
        "stop" => dispatcher.stop(),
        "cancel" => dispatcher.cancel(),
        "status" => format!("ok {} version={}", dispatcher.status(), crate::VERSION),
        "reload" => guard.reload(),
        cmd if cmd == "profile" || cmd.starts_with("profile ") => {
            guard.profile_command(cmd["profile".len()..].trim())
        }
        "quit" => {
            stop.store(true, Ordering::SeqCst);
            "ok bye".into()
        }
        _ => "error unknown command".into(),
    }
}

/// The signal flag the handlers set.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_signal: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst);
}

/// Install the handlers of `SIGTERM`, `SIGINT` and `SIGHUP`.
pub fn install_signal_handlers(stop: Arc<AtomicBool>) {
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_signal as *const () as libc::sighandler_t);
    }
    std::thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            if SIGNALLED.load(Ordering::SeqCst) {
                stop.store(true, Ordering::SeqCst);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    });
}
