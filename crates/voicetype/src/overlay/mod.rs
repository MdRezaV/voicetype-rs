//! The floating overlay: a GTK4 layer-shell card that never takes focus.
//!
//! The GTK part is loaded lazily: without a display server (or without GTK)
//! the daemon runs with an empty overlay, exactly like the original.

use std::sync::Arc;

use crate::config::OverlayConfig;
use crate::dispatcher::{NullOverlay, Overlay};

pub mod gtk_impl;

/// Build the overlay of a configuration.
pub fn create_overlay(cfg: &OverlayConfig) -> Arc<dyn Overlay> {
    if !cfg.enabled {
        return Arc::new(NullOverlay);
    }
    match gtk::GtkOverlay::new(cfg) {
        Some(overlay) => overlay,
        None => {
            crate::log::get_logger("overlay").warning(
                "the overlay could not be created — continuing without it",
            );
            Arc::new(NullOverlay)
        }
    }
}

/// The GTK part of the overlay.
pub mod gtk {
    use std::sync::Arc;

    use crate::config::OverlayConfig;
    use crate::dispatcher::Overlay;

    /// The overlay of the GTK4 layer shell.
    pub struct GtkOverlay {
        inner: Option<Arc<crate::overlay::gtk_impl::Overlay>>,
    }

    impl GtkOverlay {
        /// Build the overlay; `None` when GTK is unavailable.
        pub fn new(cfg: &OverlayConfig) -> Option<Arc<dyn crate::dispatcher::Overlay>> {
            let inner = crate::overlay::gtk_impl::Overlay::new(cfg)?;
            Some(Arc::new(GtkOverlay {
                inner: Some(inner),
            }))
        }
    }

    impl Overlay for GtkOverlay {
        fn show_listening(&self) {
            if let Some(inner) = &self.inner {
                inner.show_listening();
            }
        }
        fn set_partial(&self, text: &str) {
            if let Some(inner) = &self.inner {
                inner.set_partial(text);
            }
        }
        fn set_audio_level(&self, level: f64) {
            if let Some(inner) = &self.inner {
                inner.set_audio_level(level);
            }
        }
        fn show_processing(&self) {
            if let Some(inner) = &self.inner {
                inner.show_processing();
            }
        }
        fn show_translating(&self, text: &str) {
            if let Some(inner) = &self.inner {
                inner.show_translating(text);
            }
        }
        fn show_error(&self, message: &str) {
            if let Some(inner) = &self.inner {
                inner.show_error(message);
            }
        }
        fn show_warning(&self, message: &str) {
            if let Some(inner) = &self.inner {
                inner.show_warning(message);
            }
        }
        fn show_success(&self, text: &str, language: &str) {
            if let Some(inner) = &self.inner {
                inner.show_success(text, language);
            }
        }
        fn hide(&self) {
            if let Some(inner) = &self.inner {
                inner.hide();
            }
        }
    }
}
