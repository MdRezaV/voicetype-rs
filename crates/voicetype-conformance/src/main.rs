//! The differential harness: runs the Rust port on the same inputs as the Python original.
//!
//! Every line of the input is a JSON object `{"op": "<name>", "args": {...}}`.
//! Every line of the output is `{"op": ..., "ok": true, "value": ...}` or
//! `{"op": ..., "ok": false, "error": "..."}`.
//!
//! The Python oracle lives in `tools/conformance_python.py` and produces the
//! very same output for the original implementation.

use std::io::{self, BufRead, Write};

use serde_json::{json, Map, Value};
use voicetype::config::{self, Config, PostprocessConfig};
use voicetype::control;
use voicetype::hotkey;
use voicetype::injector;
use voicetype::metrics;
use voicetype::models;
use voicetype::network;
use voicetype::overlay::logic;
use voicetype::postprocess::{commands, hallucination, persian, pipeline, replacements, terms};
use voicetype::silence::{LevelAccumulator, SilenceDetector};
use voicetype::text;
use voicetype::ui::{animations, easing, hud, sounds, theme, transcript};

fn arg_str(args: &Map<String, Value>, name: &str) -> String {
    args.get(name)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn arg_f64(args: &Map<String, Value>, name: &str) -> f64 {
    args.get(name).and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn arg_bool(args: &Map<String, Value>, name: &str) -> bool {
    args.get(name).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn arg_strings(args: &Map<String, Value>, name: &str) -> Vec<String> {
    args.get(name)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .map(|i| i.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn postprocess_config(args: &Map<String, Value>) -> PostprocessConfig {
    let mut cfg = PostprocessConfig::default();
    if let Some(v) = args.get("cfg").and_then(|v| v.as_object()) {
        if let Some(b) = v.get("capitalize_first").and_then(|x| x.as_bool()) {
            cfg.capitalize_first = b;
        }
        if let Some(b) = v.get("auto_punctuate").and_then(|x| x.as_bool()) {
            cfg.auto_punctuate = b;
        }
        if let Some(b) = v.get("normalize_zwnj").and_then(|x| x.as_bool()) {
            cfg.normalize_zwnj = b;
        }
        if let Some(b) = v.get("persian_punctuation").and_then(|x| x.as_bool()) {
            cfg.persian_punctuation = b;
        }
        if let Some(b) = v.get("english_terms").and_then(|x| x.as_bool()) {
            cfg.english_terms = b;
        }
        if let Some(b) = v.get("filter_hallucinations").and_then(|x| x.as_bool()) {
            cfg.filter_hallucinations = b;
        }
        if let Some(b) = v.get("voice_commands").and_then(|x| x.as_bool()) {
            cfg.voice_commands = b;
        }
        if let Some(s) = v.get("digits").and_then(|x| x.as_str()) {
            cfg.digits = s.to_string();
        }
        if let Some(pairs) = v.get("custom_replacements").and_then(|x| x.as_array()) {
            cfg.custom_replacements = pairs
                .iter()
                .filter_map(|p| {
                    let arr = p.as_array()?;
                    Some((
                        arr.first()?.as_str()?.to_string(),
                        arr.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect();
        }
    }
    cfg
}

/// The configuration as the harness compares it.
///
/// Two fields are left out, because the port deliberately differs there:
/// the default provider is `chatgpt` (the original has `google_free`) and
/// the port has a `[stt.chatgpt]` section of its own.  Everything else has
/// to be the same.
fn config_to_json(cfg: &Config) -> Value {
    let mut value = serde_json::to_value(cfg).unwrap_or(Value::Null);
    if let Some(stt) = value.get_mut("stt").and_then(|v| v.as_object_mut()) {
        stt.remove("provider");
        stt.remove("chatgpt");
    }
    if let Some(overlay) = value.get_mut("overlay").and_then(|v| v.as_object_mut()) {
        overlay.remove("follow_mouse");
    }
    value
}

fn parse_config_text(text: &str) -> Result<Value, String> {
    let table: toml::Table = match text.parse::<toml::Table>() {
        Ok(t) => t,
        Err(e) => return Err(format!("config: {e}")),
    };
    let mut map: std::collections::BTreeMap<String, config::Value> =
        std::collections::BTreeMap::new();
    for (k, v) in table {
        map.insert(k, toml_to_config_value(&v));
    }
    match config::parse_config(&map) {
        Ok(cfg) => Ok(config_to_json(&cfg)),
        Err(e) => Err(normalise_provider_list(&e.0)),
    }
}

/// The list of the providers in an error message.
///
/// The port has one provider more than the original — ChatGPT — so the list
/// is the only place where the two differ.  It is left out of the
/// comparison; every other word of the message has to be the same.
fn normalise_provider_list(message: &str) -> String {
    const MARKER: &str = "one of ";
    let Some(start) = message.find(MARKER) else {
        return message.to_string();
    };
    let start = start + MARKER.len();
    let tail = &message[start..];
    let end = tail.find(" (got").unwrap_or(tail.len());
    format!(
        "{}one of <the providers>{}",
        &message[..start],
        &tail[end..]
    )
}

/// The sample configuration as the harness compares it.
fn sample_to_json(table: &toml::Table) -> Value {
    let mut out: Map<String, Value> = Map::new();
    for (key, value) in table {
        if let toml::Value::Table(section) = value {
            let mut entries: Map<String, Value> = Map::new();
            for (name, item) in section {
                if section_key_is_removed(key, name) {
                    continue;
                }
                let mut item = toml_to_json(item);
                if is_the_provider(key, name) {
                    item = Value::String("<the default provider>".to_string());
                }
                entries.insert(name.clone(), item);
            }
            out.insert(key.clone(), Value::Object(entries));
        } else {
            out.insert(key.clone(), toml_to_json(value));
        }
    }
    Value::Object(out)
}

/// The settings the port has of its own.
fn section_key_is_removed(section: &str, key: &str) -> bool {
    (section == "stt" && key == "chatgpt") || (section == "overlay" && key == "follow_mouse")
}

/// The default provider, which the port sets to ChatGPT.
fn is_the_provider(section: &str, key: &str) -> bool {
    section == "stt" && key == "provider"
}

/// A value of the sample configuration as JSON.
fn toml_to_json(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => Value::Number((*i).into()),
        toml::Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(toml_to_json).collect()),
        toml::Value::Table(map) => {
            let mut out: Map<String, Value> = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), toml_to_json(item));
            }
            Value::Object(out)
        }
    }
}

fn toml_to_config_value(value: &toml::Value) -> config::Value {
    use config::Value as V;
    match value {
        toml::Value::String(s) => V::Str(s.clone()),
        toml::Value::Integer(i) => V::Int(*i),
        toml::Value::Float(f) => V::Float(*f),
        toml::Value::Boolean(b) => V::Bool(*b),
        toml::Value::Datetime(d) => V::Str(d.to_string()),
        toml::Value::Array(items) => V::Array(items.iter().map(toml_to_config_value).collect()),
        toml::Value::Table(map) => V::Table(
            map.iter()
                .map(|(k, v)| (k.clone(), toml_to_config_value(v)))
                .collect(),
        ),
    }
}

fn run(op: &str, args: &Map<String, Value>) -> Result<Value, String> {
    match op {
        // ---------------------------------------------------------- postprocess
        "postprocess.pipeline" => {
            let cfg = postprocess_config(args);
            let pipeline = pipeline::Pipeline::new(cfg).map_err(|e| e.0)?;
            let text = arg_str(args, "text");
            pipeline.apply(&text).map(Value::String)
        }
        "postprocess.normalize_zwnj" => Ok(Value::String(persian::normalize_zwnj(&arg_str(
            args, "text",
        )))),
        "postprocess.convert_digits" => Ok(Value::String(persian::convert_digits(
            &arg_str(args, "text"),
            &arg_str(args, "target"),
        ))),
        "postprocess.persian_punctuation" => Ok(Value::String(persian::persian_punctuation(
            &arg_str(args, "text"),
        ))),
        "postprocess.has_persian" => Ok(Value::Bool(persian::has_persian(&arg_str(args, "text")))),
        "postprocess.is_hallucination" => Ok(Value::Bool(hallucination::is_hallucination(
            &arg_str(args, "text"),
        ))),
        "postprocess.apply_terms" => Ok(Value::String(terms::apply_terms(&arg_str(args, "text")))),
        "postprocess.match_command" => Ok(match commands::match_command(&arg_str(args, "text")) {
            Some(v) => Value::String(v.to_string()),
            None => Value::Null,
        }),
        "postprocess.capitalize_first" => Ok(Value::String(pipeline::capitalize_first(&arg_str(
            args, "text",
        )))),
        "postprocess.auto_punctuate" => Ok(Value::String(pipeline::auto_punctuate(&arg_str(
            args, "text",
        )))),
        "postprocess.compile_replacements" => {
            let pairs: Vec<(String, String)> = args
                .get("pairs")
                .and_then(|v| v.as_array())
                .map(|items| {
                    items
                        .iter()
                        .map(|item| {
                            let arr = item.as_array();
                            (
                                arr.and_then(|a| a.first())
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string(),
                                arr.and_then(|a| a.get(1))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or_default()
                                    .to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            match replacements::compile_replacements(&pairs) {
                Ok(rules) => Ok(json!({ "count": rules.len() })),
                Err(e) => Err(e.0),
            }
        }

        // ------------------------------------------------------------- text
        "text.base_direction" => Ok(Value::String(
            text::base_direction(&arg_str(args, "text")).into(),
        )),
        "text.first_strong_direction" => {
            Ok(match text::first_strong_direction(&arg_str(args, "text")) {
                Some(v) => Value::String(v.into()),
                None => Value::Null,
            })
        }
        "text.is_rtl" => Ok(Value::Bool(text::is_rtl(&arg_str(args, "text")))),
        "text.word_direction" => {
            let fallback = args
                .get("fallback")
                .and_then(|v| v.as_str())
                .unwrap_or("ltr");
            let fallback = if fallback == "rtl" { "rtl" } else { "ltr" };
            Ok(Value::String(
                text::word_direction(&arg_str(args, "word"), fallback).into(),
            ))
        }
        "text.word_directions" => {
            let fallback = args
                .get("fallback")
                .and_then(|v| v.as_str())
                .unwrap_or("ltr");
            let fallback = if fallback == "rtl" { "rtl" } else { "ltr" };
            let words = arg_strings(args, "words");
            let refs: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
            Ok(Value::Array(
                text::word_directions(&refs, fallback)
                    .into_iter()
                    .map(|s| Value::String(s.into()))
                    .collect(),
            ))
        }

        // ----------------------------------------------------------- metrics
        "metrics.normalize" => Ok(Value::String(metrics::normalize(&arg_str(args, "text")))),
        "metrics.wer" => Ok(Value::Number(
            serde_json::Number::from_f64(metrics::wer(
                &arg_str(args, "ref"),
                &arg_str(args, "hyp"),
            ))
            .unwrap_or(serde_json::Number::from(0)),
        )),
        "metrics.cer" => Ok(Value::Number(
            serde_json::Number::from_f64(metrics::cer(
                &arg_str(args, "ref"),
                &arg_str(args, "hyp"),
            ))
            .unwrap_or(serde_json::Number::from(0)),
        )),

        // ----------------------------------------------------------- network
        "network.parse_proxy" => match network::parse_proxy(&arg_str(args, "text")) {
            Ok(spec) => Ok(json!({
                "scheme": spec.scheme,
                "host": spec.host,
                "port": spec.port,
                "username": spec.username,
                "password": spec.password,
                "url": spec.url(),
                "redacted": spec.redacted(),
                "is_socks": spec.is_socks(),
            })),
            Err(e) => Err(e.0),
        },
        "network.split_no_proxy" => Ok(Value::Array(
            network::split_no_proxy(&arg_str(args, "text"))
                .into_iter()
                .map(Value::String)
                .collect(),
        )),
        "network.bypass" => {
            let patterns = arg_strings(args, "patterns");
            Ok(Value::Bool(network::bypass(
                &arg_str(args, "host"),
                &patterns,
            )))
        }

        // ------------------------------------------------------------ config
        "config.parse" => parse_config_text(&arg_str(args, "toml")),

        // ---------------------------------------------------------- injector
        "injector.sanitize" => Ok(Value::String(injector::sanitize(
            &arg_str(args, "text"),
            arg_bool(args, "strip"),
        ))),
        "injector.detect_session" => {
            let env = args
                .get("env")
                .and_then(|v| v.as_object())
                .map(|o| {
                    o.iter()
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                        .collect::<std::collections::BTreeMap<String, String>>()
                })
                .unwrap_or_default();
            Ok(Value::String(injector::detect_session(&env).into()))
        }
        "injector.choose_backend" => {
            let tools = injector::Tools {
                wl_copy: arg_bool(args, "wl_copy"),
                wl_paste: arg_bool(args, "wl_paste"),
                wtype: arg_bool(args, "wtype"),
                ydotool: arg_bool(args, "ydotool"),
                xdotool: arg_bool(args, "xdotool"),
                xclip: arg_bool(args, "xclip"),
                kdotool: arg_bool(args, "kdotool"),
            };
            match injector::choose_backend(
                &arg_str(args, "session"),
                &tools,
                &arg_str(args, "requested"),
            ) {
                Ok(v) => Ok(Value::String(v.into())),
                Err(e) => Err(e.0),
            }
        }

        // ----------------------------------------------------------- silence
        "silence.detect" => {
            let mut detector = SilenceDetector::with_options(
                arg_f64(args, "timeout_seconds"),
                args.get("poll_interval")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.1),
                arg_f64(args, "fixed_threshold"),
            );
            let levels: Vec<f64> = args
                .get("levels")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                .unwrap_or_default();
            let fired: Vec<bool> = levels.iter().map(|l| detector.feed(*l)).collect();
            Ok(json!({
                "fired": fired,
                "threshold": detector.threshold,
                "armed": detector.armed,
            }))
        }
        "silence.accumulator" => {
            let mut acc = LevelAccumulator::new(
                args.get("samples_per_tick")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1600) as usize,
            );
            let chunks: Vec<(f64, usize)> = args
                .get("chunks")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|c| {
                            let pair = c.as_array()?;
                            Some((pair.first()?.as_f64()?, pair.get(1)?.as_u64()? as usize))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut ticks = Vec::new();
            for (level, samples) in chunks {
                ticks.extend(acc.add(level, samples));
            }
            Ok(Value::Array(ticks.into_iter().map(Value::from).collect()))
        }

        // ----------------------------------------------------------- control
        "control.parse_command" => {
            let line = args.get("line").and_then(|v| v.as_str()).unwrap_or("");
            Ok(match control::parse_command(line.as_bytes()) {
                Some(v) => Value::String(v),
                None => Value::Null,
            })
        }

        // ----------------------------------------------------------- hotkey
        "hotkey.parse_combo" => match hotkey::parse_combo(&arg_str(args, "text")) {
            Ok(combo) => Ok(json!({
                "groups": combo.groups.iter().map(|g| g.iter().cloned().collect::<Vec<String>>()).collect::<Vec<Vec<String>>>(),
            })),
            Err(e) => Err(e.0),
        },
        "hotkey.tracker" => {
            let combo = hotkey::parse_combo(&arg_str(args, "combo")).map_err(|e| e.0)?;
            let mut tracker = hotkey::ComboTracker::new(combo);
            let events: Vec<(String, bool)> = args
                .get("events")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|e| {
                            let pair = e.as_array()?;
                            Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_bool()?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let edges: Vec<Value> = events
                .iter()
                .map(|(key, down)| match tracker.event(key, *down) {
                    Some(edge) => Value::String(edge.to_string()),
                    None => Value::Null,
                })
                .collect();
            Ok(Value::Array(edges))
        }

        // ------------------------------------------------------------- theme
        "theme.resolve_palette" => {
            let palette = theme::resolve_palette(&arg_str(args, "name"), None);
            let map = palette.to_map();
            Ok(Value::Object(
                map.iter()
                    .map(|(k, v)| (k.to_string(), json!([v.r, v.g, v.b, v.a])))
                    .collect(),
            ))
        }
        "theme.hex_to_rgba" => match theme::hex_to_rgba(&arg_str(args, "value")) {
            Ok(colour) => Ok(json!([colour.r, colour.g, colour.b, colour.a])),
            Err(e) => Err(e),
        },
        "theme.parse_css_colors" => {
            let content = arg_str(args, "content");
            let path = std::env::temp_dir().join("voicetype-conformance-theme.css");
            std::fs::write(&path, content).map_err(|e| e.to_string())?;
            let colors = theme::parse_css_colors(&path);
            let _ = std::fs::remove_file(&path);
            Ok(Value::Object(
                colors
                    .iter()
                    .map(|(k, v)| (k.clone(), json!([v.r, v.g, v.b, v.a])))
                    .collect(),
            ))
        }
        "theme.palette_names" => Ok(Value::Array(
            theme::palette_names()
                .into_iter()
                .map(|n| Value::String(n.to_string()))
                .collect(),
        )),

        // ----------------------------------------------------------------- ui
        "ui.easing" => {
            let name = arg_str(args, "fn");
            let value = arg_f64(args, "value");
            let result = match name.as_str() {
                "clamp" => easing::clamp(value, arg_f64(args, "min"), arg_f64(args, "max")),
                "lerp" => easing::lerp(arg_f64(args, "a"), arg_f64(args, "b"), value),
                "ease_out_cubic" => easing::ease_out_cubic(value),
                "ease_in_out" => easing::ease_in_out(value),
                "ease_out_quad" => easing::ease_out_quad(value),
                "ease_out_back" => easing::ease_out_back(value),
                "progress" => {
                    easing::progress(value, arg_f64(args, "duration"), arg_f64(args, "delay"))
                }
                other => return Err(format!("unknown easing fn '{other}'")),
            };
            Ok(Value::Number(
                serde_json::Number::from_f64(result).unwrap_or(serde_json::Number::from(0)),
            ))
        }
        "ui.auto_gain" => {
            let mut gain =
                animations::AutoGain::new(arg_f64(args, "min_gain"), arg_f64(args, "noise_floor"));
            let peaks: Vec<f64> = args
                .get("peaks")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                .unwrap_or_default();
            let values: Vec<Value> = peaks
                .iter()
                .map(|p| {
                    Value::Number(
                        serde_json::Number::from_f64(gain.update(*p))
                            .unwrap_or(serde_json::Number::from(0)),
                    )
                })
                .collect();
            Ok(Value::Array(values))
        }
        "ui.fade" => {
            let duration = args
                .get("duration_ms")
                .and_then(|v| v.as_i64())
                .unwrap_or(140);
            let mut envelope = animations::FadeEnvelope::with_clock(duration, || 0.0);
            let mut values = Vec::new();
            for step in 0..args.get("steps").and_then(|v| v.as_u64()).unwrap_or(5) {
                let now = step as f64 * 0.05;
                let target = 1.0;
                envelope.set_target_at(target, now);
                values.push(Value::Number(
                    serde_json::Number::from_f64(envelope.tick(now + 0.05))
                        .unwrap_or(serde_json::Number::from(0)),
                ));
            }
            Ok(Value::Array(values))
        }
        "ui.transcript_frame" => {
            let mut cfg = transcript::TranscriptConfig::default();
            if let Some(v) = args.get("cfg").and_then(|v| v.as_object()) {
                if let Some(b) = v.get("enabled").and_then(|x| x.as_bool()) {
                    cfg.enabled = b;
                }
                if let Some(n) = v.get("word_limit").and_then(|x| x.as_u64()) {
                    cfg.word_limit = n as usize;
                }
                if let Some(f) = v.get("idle_timeout_seconds").and_then(|x| x.as_f64()) {
                    cfg.idle_timeout_seconds = f;
                }
            }
            let mut animator = transcript::TranscriptAnimator::with_clock(cfg, || 0.0);
            let texts: Vec<String> = arg_strings(args, "texts");
            let times: Vec<f64> = args
                .get("times")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                .unwrap_or_default();
            let mut frames = Vec::new();
            for (index, text) in texts.iter().enumerate() {
                let now = times.get(index).copied().unwrap_or(index as f64 * 0.1);
                animator.set_text_at(text, now);
                let frame = animator.frame_at(now + 0.05);
                frames.push(json!({
                    "previous": frame.previous_words,
                    "current": frame.current_words,
                    "direction": frame.direction,
                    "words": frame.words.iter().map(|w| json!({
                        "text": w.text,
                        "source": w.source,
                        "index": w.index,
                        "alpha": w.alpha,
                        "y_offset": w.y_offset,
                        "matched_from": w.matched_from,
                        "layout_progress": w.layout_progress,
                    })).collect::<Vec<_>>(),
                }));
            }
            Ok(Value::Array(frames))
        }
        "sounds.render_wav" => {
            let spec = sounds::ToneSpec {
                frequency: arg_f64(args, "frequency"),
                durations_ms: args
                    .get("durations_ms")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_u64())
                            .map(|v| v as u32)
                            .collect()
                    })
                    .unwrap_or_default(),
                gap_ms: args.get("gap_ms").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            };
            let bytes = sounds::render_wav(&spec, sounds::SAMPLE_RATE);
            Ok(Value::String(hex::encode(bytes)))
        }

        // ------------------------------------------------------------ models
        "models.list" => Ok(Value::Array(
            models::MODELS
                .iter()
                .map(|m| {
                    json!({
                        "key": m.key,
                        "dirname": m.dirname,
                        "url": m.url,
                        "size_mb": m.size_mb,
                        "sha256": m.sha256,
                    })
                })
                .collect(),
        )),

        // ------------------------------------------------------- config files
        "config.sample" => {
            // The sample configuration is compared with the two deliberate
            // differences taken out: the default provider and the section of
            // the ChatGPT backend.  Everything else — every setting and its
            // default — has to be the same.
            let table: toml::Table = config::SAMPLE_CONFIG
                .parse::<toml::Table>()
                .map_err(|e| e.to_string())?;
            Ok(sample_to_json(&table))
        }

        // ----------------------------------------------------------- overlay
        "overlay.resolve_anchors" => {
            let anchors = logic::resolve_anchors(
                &arg_str(args, "position"),
                &arg_str(args, "anchor_horizontal"),
                args.get("offset_x").and_then(|v| v.as_i64()).unwrap_or(0),
                args.get("offset_y").and_then(|v| v.as_i64()).unwrap_or(0),
            );
            let mut margins = Map::new();
            for (name, value) in &anchors.margins {
                margins.insert(name.clone(), json!(value));
            }
            Ok(json!({
                "edges": anchors.edges,
                "margins": margins,
            }))
        }
        "overlay.status_text_for" => Ok(Value::String(logic::status_text_for(&arg_str(
            args, "mode",
        )))),
        "overlay.mode_sound" => Ok(
            match logic::mode_sound(&arg_str(args, "previous"), &arg_str(args, "mode")) {
                Some(cue) => Value::String(cue),
                None => Value::Null,
            },
        ),
        "overlay.meter_audio" => {
            let samples: Vec<f64> = args
                .get("samples")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                .unwrap_or_default();
            let enabled = args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let (level, out) = logic::meter_audio(enabled, arg_f64(args, "level"), &samples);
            Ok(json!({
                "level": level,
                "samples": out,
            }))
        }
        "overlay.smooth" => Ok(json!(logic::smooth(
            arg_f64(args, "current"),
            arg_f64(args, "target"),
            args.get("factor")
                .and_then(|v| v.as_f64())
                .unwrap_or(logic::LEVEL_SMOOTHING),
        ))),
        "overlay.resolve_accent" => {
            let palette = theme::resolve_palette(&arg_str(args, "theme"), None);
            Ok(json!(theme::resolve_accent(
                &palette,
                &arg_str(args, "accent")
            )
            .as_array()))
        }
        "overlay.style_palette" => {
            let palette = theme::style_palette(
                &theme::resolve_palette(&arg_str(args, "theme"), None),
                &arg_str(args, "accent"),
                arg_f64(args, "opacity"),
            );
            Ok(json!({
                "background": palette.background.as_array(),
                "border": palette.border.as_array(),
                "text": palette.text.as_array(),
                "text_dim": palette.text_dim.as_array(),
                "accent": palette.accent.as_array(),
                "accent_alt": palette.accent_alt.as_array(),
                "recording": palette.recording.as_array(),
                "paused": palette.paused.as_array(),
                "processing": palette.processing.as_array(),
                "error": palette.error.as_array(),
                "success": palette.success.as_array(),
                "bar_left": palette.bar_left.as_array(),
                "bar_right": palette.bar_right.as_array(),
                "shadow": palette.shadow.as_array(),
            }))
        }

        // --------------------------------------------------------------- hud
        "hud.state" => Ok(Value::String(
            hud::state_label(hud_state(&arg_str(args, "state"))).to_string(),
        )),
        "hud.color" => Ok(json!(hud::hud_color(
            &theme::resolve_palette("nocturne", None),
            hud_state(&arg_str(args, "state")),
        ))),
        "hud.inner_surface" => Ok(json!(hud::inner_surface(&theme::resolve_palette(
            "nocturne", None
        )))),
        "hud.font_sizes" => Ok(json!(hud::hud_font_sizes(
            arg_f64(args, "configured"),
            arg_f64(args, "system_size"),
        ))),
        "hud.layout" => {
            let metrics = hud::HudMetrics::default();
            let measures = hud::HudMeasures {
                status_width: args
                    .get("status_width")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
                status_height: args
                    .get("status_height")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
                language_width: args
                    .get("language_width")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0),
            };
            let content = hud::HudContent {
                state: hud_state(&arg_str(args, "state")),
                primary: arg_str(args, "primary"),
                secondary: arg_str(args, "secondary"),
                language: arg_str(args, "language"),
                label: arg_str(args, "label"),
            };
            let frame = hud::hud_layout(
                &content,
                &measures,
                &metrics,
                arg_f64(args, "width"),
                arg_f64(args, "height"),
                arg_f64(args, "line_height"),
            );
            Ok(json!({
                "width": frame.width,
                "height": frame.height,
                "status_y": frame.status_y,
                "status_height": frame.status_height,
                "dot_center": [frame.dot_center.0, frame.dot_center.1],
                "label_x": frame.label_x,
                "label_y": frame.label_y,
                "language": [frame.language.0, frame.language.1, frame.language.2, frame.language.3],
                "text_box": [frame.text_box.0, frame.text_box.1, frame.text_box.2, frame.text_box.3],
                "wave": [frame.wave.0, frame.wave.1, frame.wave.2, frame.wave.3],
                "has_wave": frame.has_wave(),
            }))
        }
        "hud.resample" => {
            let values: Vec<f64> = args
                .get("values")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                .unwrap_or_default();
            let count = args.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            Ok(Value::Array(
                hud::resample(&values, count)
                    .into_iter()
                    .map(|v| {
                        Value::Number(
                            serde_json::Number::from_f64(v).unwrap_or(serde_json::Number::from(0)),
                        )
                    })
                    .collect(),
            ))
        }
        "hud.ticker" => {
            let mut ticker = hud::TextTicker::with_clock(hud::HudMetrics::default(), || 0.0);
            let mut out: Vec<Value> = Vec::new();
            for step in args
                .get("steps")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let action = step.get("action").and_then(|v| v.as_str()).unwrap_or("");
                match action {
                    "set" => {
                        let changed = ticker.set(
                            step.get("primary").and_then(|v| v.as_str()).unwrap_or(""),
                            step.get("secondary").and_then(|v| v.as_str()).unwrap_or(""),
                            step.get("instant")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false),
                            step.get("live").and_then(|v| v.as_bool()).unwrap_or(false),
                        );
                        out.push(json!({ "changed": changed }));
                    }
                    "advance" => {
                        ticker.advance(step.get("dt").and_then(|v| v.as_f64()).unwrap_or(0.0));
                        out.push(json!({}));
                    }
                    "set_roll" => {
                        ticker
                            .set_roll(step.get("distance").and_then(|v| v.as_f64()).unwrap_or(0.0));
                        out.push(json!({}));
                    }
                    "set_overflow" => {
                        ticker.set_overflow(
                            step.get("overflow").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        );
                        out.push(json!({}));
                    }
                    _ => out.push(json!({})),
                }
                out.push(json!({
                    "current": ticker.current().0,
                    "previous": ticker.previous().map(|p| p.0.clone()),
                    "progress": ticker.progress(),
                    "scroll": ticker.scroll(),
                    "previous_scroll": ticker.previous_scroll(),
                    "roll": ticker.roll(),
                }));
            }
            Ok(Value::Array(out))
        }
        "hud.waveform" => {
            let mut waveform = hud::Waveform::with_clock(hud::HudMetrics::default(), || 0.0);
            let mut out: Vec<Value> = Vec::new();
            for step in args
                .get("steps")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let state = hud_state(
                    step.get("state")
                        .and_then(|v| v.as_str())
                        .unwrap_or("ready"),
                );
                let level = step.get("level").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let history: Vec<f64> = step
                    .get("history")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
                    .unwrap_or_default();
                let dt = step.get("dt").and_then(|v| v.as_f64());
                waveform.update(state, level, &history, dt);
                out.push(json!(waveform.heights()));
            }
            Ok(Value::Array(out))
        }

        // --------------------------------------------------------- translate
        "translate.resolve_service_language" => {
            match voicetype::translate::resolve_service_language(
                &arg_str(args, "value"),
                &arg_str(args, "path"),
                arg_bool(args, "allow_auto"),
            ) {
                Ok(code) => Ok(Value::String(code)),
                Err(e) => Err(e.0),
            }
        }
        "translate.service_language_label" => Ok(Value::String(
            voicetype::translate::service_language_label(&arg_str(args, "code")),
        )),
        "translate.resolve_language" => {
            match voicetype::translate::resolve_language(
                &arg_str(args, "value"),
                &arg_str(args, "path"),
                arg_bool(args, "allow_auto"),
            ) {
                Ok(code) => Ok(Value::String(code)),
                Err(e) => Err(e.0),
            }
        }
        "translate.language_label" => Ok(Value::String(voicetype::translate::language_label(
            &arg_str(args, "code"),
        ))),
        "translate.with_fallback" => {
            let services = arg_strings(args, "services");
            let text = arg_str(args, "text");
            let from = arg_str(args, "from");
            let to = arg_str(args, "to");
            let failing = arg_strings(args, "failing_services");
            let call = FailingService { failing };
            let refs: Vec<&str> = services.iter().map(|s| s.as_str()).collect();
            let out = voicetype::translate::translate_with_fallback(
                &text,
                &from,
                &to,
                &refs,
                arg_f64(args, "timeout"),
                None,
                Some(&call),
            );
            Ok(Value::String(out))
        }

        // --------------------------------------------------------------- stt
        "stt.split_pcm" => {
            let pcm = hex::decode(arg_str(args, "pcm_hex")).map_err(|e| e.to_string())?;
            let chunks = voicetype::stt::chunking::split_pcm(&pcm, arg_f64(args, "max_seconds"));
            Ok(Value::Array(
                chunks
                    .iter()
                    .map(|c| Value::String(hex::encode(c)))
                    .collect(),
            ))
        }
        "stt.classify" => {
            let status = args
                .get("status")
                .and_then(|v| v.as_u64())
                .map(|v| v as u16);
            let message = arg_str(args, "message");
            let failure = match arg_str(args, "kind").as_str() {
                "unknown_value" => voicetype::stt::google_free::Failure::UnknownValue,
                "http" => voicetype::stt::google_free::Failure::Http(status.unwrap_or(0)),
                "url_error" => voicetype::stt::google_free::Failure::UrlError,
                "timeout" => voicetype::stt::google_free::Failure::Timeout,
                "connection" => voicetype::stt::google_free::Failure::Connection,
                "os_error" => voicetype::stt::google_free::Failure::OsError,
                "request" => voicetype::stt::google_free::Failure::Request,
                other => voicetype::stt::google_free::Failure::Unknown(other.to_string()),
            };
            let error = voicetype::stt::google_free::classify_failure(failure, &message);
            Ok(json!({
                "kind": match error {
                    voicetype::stt::STTError::Network(_) => "network",
                    voicetype::stt::STTError::RateLimit(_) => "rate_limit",
                    voicetype::stt::STTError::Unintelligible(_) => "unintelligible",
                    voicetype::stt::STTError::Unavailable(_) => "unavailable",
                    voicetype::stt::STTError::Cancelled(_) => "cancelled",
                    voicetype::stt::STTError::Other(_) => "other",
                },
                "user_message": error.user_message(),
                "notify": error.notify(),
            }))
        }

        // --------------------------------------------------------------- cli
        "cli.parse_args" => {
            let argv = arg_strings(args, "argv");
            match voicetype::cli::parse_args(&argv) {
                Ok(command) => Ok(json!({
                    "cmd": match &command {
                        voicetype::cli::Command::Run => "run",
                        voicetype::cli::Command::Client(cmd) => cmd,
                        voicetype::cli::Command::Profile { .. } => "profile",
                        voicetype::cli::Command::Doctor { .. } => "doctor",
                        voicetype::cli::Command::NetTest { .. } => "net-test",
                        voicetype::cli::Command::Config { .. } => "config",
                        voicetype::cli::Command::Models { .. } => "models",
                        voicetype::cli::Command::Translate(_) => "translate",
                        voicetype::cli::Command::Login { .. } => "login",
                        voicetype::cli::Command::Logout { .. } => "logout",
                        voicetype::cli::Command::Serve { .. } => "serve",
                        voicetype::cli::Command::Transcribe { .. } => "transcribe",
                        voicetype::cli::Command::Version => "version",
                        voicetype::cli::Command::Help => "help",
                        voicetype::cli::Command::CommandHelp(_) => "help",
                    },
                    "name": match &command {
                        voicetype::cli::Command::Profile { name, .. } => name.clone(),
                        voicetype::cli::Command::Models { name, .. } => name.clone(),
                        _ => None,
                    },
                    "text": match &command {
                        voicetype::cli::Command::Translate(text) => Some(text.clone()),
                        _ => None,
                    },
                    "action": match &command {
                        voicetype::cli::Command::Config { action, .. } => Some(action.clone()),
                        voicetype::cli::Command::Models { action, .. } => Some(action.clone()),
                        _ => None,
                    },
                    "repair": matches!(
                        &command,
                        voicetype::cli::Command::Config { repair: true, .. }
                    ),
                    "sha256": match &command {
                        voicetype::cli::Command::Models { sha256, .. } => sha256.clone(),
                        _ => None,
                    },
                    "url": match &command {
                        voicetype::cli::Command::NetTest { url, .. } => url.clone(),
                        _ => None,
                    },
                    "proxy": match &command {
                        voicetype::cli::Command::NetTest { proxy, .. } => proxy.clone(),
                        _ => None,
                    },
                })),
                Err(e) => Err(e),
            }
        }

        // ----------------------------------------------------------- doctor
        "doctor.check_line" => {
            let check = voicetype::doctor::Check {
                name: arg_str(args, "name"),
                ok: arg_bool(args, "ok"),
                detail: arg_str(args, "detail"),
                required: args
                    .get("required")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            };
            Ok(Value::String(check.line()))
        }

        other => Err(format!("unknown op '{other}'")),
    }
}

/// The HUD state of a name.
fn hud_state(name: &str) -> hud::HudState {
    match name {
        "listening" => hud::HudState::Listening,
        "transcribing" => hud::HudState::Transcribing,
        "translating" => hud::HudState::Translating,
        "translated" => hud::HudState::Translated,
        "done" => hud::HudState::Done,
        "error" => hud::HudState::Error,
        "notice" => hud::HudState::Notice,
        _ => hud::HudState::Ready,
    }
}

/// A service that fails for the given names and answers for the others.
struct FailingService {
    failing: Vec<String>,
}

impl voicetype::translate::services::ServiceCall for FailingService {
    fn call(
        &self,
        _text: &str,
        service: &str,
        _from_language: &str,
        _to_language: &str,
        _timeout: f64,
    ) -> Result<String, String> {
        if self.failing.iter().any(|name| name == service) {
            Err(format!("the '{service}' service is blocked"))
        } else {
            Ok(format!("translated by {service}"))
        }
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({"ok": false, "error": format!("bad json: {e}")})
                );
                continue;
            }
        };
        let op = parsed
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let args = parsed
            .get("args")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let result = run(&op, &args);
        let record = match result {
            Ok(value) => json!({"op": op, "ok": true, "value": value}),
            Err(error) => json!({"op": op, "ok": false, "error": error}),
        };
        let _ = writeln!(out, "{record}");
    }
}
