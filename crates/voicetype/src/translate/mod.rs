//! Optional translation of the transcript (Google Translate via the free services).
//!
//! Switched off by default (`[translate] enabled = false`).  When it is on,
//! every finished transcript is translated into `[translate] language`
//! (English by default) right before it is injected.  The live preview in the
//! overlay always shows the text as it was spoken.

pub mod base;
pub mod google;
pub mod services;

use std::sync::Arc;

use crate::config::{ConfigError, PostprocessConfig, TranslateConfig};
use crate::log::WarningCallback;
use crate::postprocess::pipeline::{auto_punctuate, capitalize_first};

pub use base::{TranslateError, Translator};
pub use google::{language_label, language_tables, resolve_language, GoogleTranslator};
pub use services::{
    probe_services, resolve_service_language, service_language_label, services_available,
    translate_fa_to_en, translate_with_fallback, ServiceTranslator, INSTALL_HINT, SERVICE_ORDER,
};

/// The translator of the configuration.
///
/// `cfg.backend` picks the implementation: `services` uses the fallback chain,
/// `googletrans` uses the single service and `auto` prefers the chain.
/// A factory that translates one text.
pub type TranslatorFactory<'a> = Box<dyn Fn(&str) -> Result<String, String> + 'a>;

pub fn build_translator(
    cfg: &TranslateConfig,
    proxy: &str,
    on_warning: Option<WarningCallback>,
) -> Result<Option<Arc<dyn Translator>>, ConfigError> {
    if !cfg.enabled {
        return Ok(None);
    }
    let backend = cfg.backend.trim().to_lowercase();
    if !matches!(backend.as_str(), "auto" | "services" | "googletrans") {
        return Err(ConfigError(format!(
            "config: 'translate.backend' is not a known backend: '{}'",
            cfg.backend
        )));
    }
    if matches!(backend.as_str(), "auto" | "services") {
        if !services_available() {
            if backend == "services" {
                return Err(ConfigError(format!(
                    "config: translation needs the translators package: {INSTALL_HINT}"
                )));
            }
            crate::log::get_logger("translate")
                .info("the translators package is missing; using py-googletrans instead");
        } else {
            match build_service_translator(cfg, proxy, on_warning.clone()) {
                Ok(translator) => return Ok(Some(translator)),
                Err(e) => {
                    if backend == "services" {
                        return Err(e);
                    }
                    crate::log::get_logger("translate").info(&format!(
                        "the fallback chain is unavailable ({e}); using py-googletrans instead"
                    ));
                }
            }
        }
    }
    Ok(Some(build_googletrans_translator(cfg, proxy, on_warning)))
}

fn build_service_translator(
    cfg: &TranslateConfig,
    _proxy: &str,
    on_warning: Option<WarningCallback>,
) -> Result<Arc<dyn Translator>, ConfigError> {
    let target = resolve_service_language(&cfg.language, "translate.language", false)?;
    let source = resolve_service_language(&cfg.source, "translate.source", true)?;
    crate::log::get_logger("translate").info(&format!(
        "translation enabled: {source} → {target} (services: {})",
        SERVICE_ORDER.join(", ")
    ));
    Ok(Arc::new(ServiceTranslator::new(
        &target,
        &source,
        cfg.timeout_seconds,
        on_warning,
    )))
}

fn build_googletrans_translator(
    cfg: &TranslateConfig,
    proxy: &str,
    on_warning: Option<WarningCallback>,
) -> Arc<dyn Translator> {
    let target = resolve_language(&cfg.language, "translate.language", false)
        .unwrap_or_else(|_| cfg.language.clone());
    let source = resolve_language(&cfg.source, "translate.source", true)
        .unwrap_or_else(|_| cfg.source.clone());
    crate::log::get_logger("translate").info(&format!(
        "translation enabled: {source} → {target} (googletrans)"
    ));
    Arc::new(GoogleTranslator::new(
        &target,
        &source,
        cfg.timeout_seconds,
        proxy,
        on_warning,
    ))
}

/// Check the configured languages for the configured backend.
///
/// In the `auto` mode a language is valid when at least one backend knows it.
pub fn check_translate_config(cfg: &TranslateConfig) -> Result<(), ConfigError> {
    let backend = cfg.backend.trim().to_lowercase();
    let mut problems: Vec<ConfigError> = Vec::new();
    if matches!(backend.as_str(), "auto" | "services") {
        if let Err(e) = resolve_service_language(&cfg.language, "translate.language", false) {
            if backend == "services" {
                return Err(e);
            }
            problems.push(e);
        }
        if let Err(e) = resolve_service_language(&cfg.source, "translate.source", true) {
            if backend == "services" {
                return Err(e);
            }
            problems.push(e);
        }
    }
    if matches!(backend.as_str(), "auto" | "googletrans") {
        if let Err(e) = resolve_language(&cfg.language, "translate.language", false) {
            if backend == "googletrans" {
                return Err(e);
            }
            problems.push(e);
        }
        if let Err(e) = resolve_language(&cfg.source, "translate.source", true) {
            if backend == "googletrans" {
                return Err(e);
            }
            problems.push(e);
        }
    }
    match problems.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// post-process → translate → final polish.
///
/// The Persian clean-up runs on the text as it was spoken, the translation
/// rewrites it in the target language, and the capitalisation and the
/// sentence-final mark are applied once more to the result.
pub fn translate_stage<'a>(
    pipeline: &'a crate::postprocess::Pipeline,
    translator: Option<&'a Arc<dyn Translator>>,
    post: &'a PostprocessConfig,
) -> TranslatorFactory<'a> {
    Box::new(move |text: &str| {
        let text = pipeline.apply(text)?;
        if text.trim().is_empty() {
            // a spoken command ("new line") is injected as it is
            return Ok(text);
        }
        let Some(translator) = translator else {
            return Ok(text);
        };
        let mut out = translator.translate(&text);
        if post.capitalize_first {
            out = capitalize_first(&out);
        }
        if post.auto_punctuate {
            out = auto_punctuate(&out);
        }
        Ok(out)
    })
}
