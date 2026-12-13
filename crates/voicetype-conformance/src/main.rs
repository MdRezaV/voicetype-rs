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
use voicetype::injector;
use voicetype::metrics;
use voicetype::network;
use voicetype::postprocess::{commands, hallucination, persian, pipeline, replacements, terms};
use voicetype::text;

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

fn config_to_json(cfg: &Config) -> Value {
    serde_json::to_value(cfg).unwrap_or(Value::Null)
}

fn parse_config_text(text: &str) -> Result<Value, String> {
    let table: toml::Table = match text.parse::<toml::Table>() {
        Ok(t) => t,
        Err(e) => return Err(format!("config: {e}")),
    };
    let mut map: std::collections::BTreeMap<String, config::Value> = std::collections::BTreeMap::new();
    for (k, v) in table {
        map.insert(k, toml_to_config_value(&v));
    }
    match config::parse_config(&map) {
        Ok(cfg) => Ok(config_to_json(&cfg)),
        Err(e) => Err(e.0),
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
        "postprocess.normalize_zwnj" => Ok(Value::String(persian::normalize_zwnj(&arg_str(args, "text")))),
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
        "postprocess.capitalize_first" => Ok(Value::String(pipeline::capitalize_first(
            &arg_str(args, "text"),
        ))),
        "postprocess.auto_punctuate" => Ok(Value::String(pipeline::auto_punctuate(
            &arg_str(args, "text"),
        ))),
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
        "text.base_direction" => Ok(Value::String(text::base_direction(&arg_str(args, "text")).into())),
        "text.first_strong_direction" => Ok(match text::first_strong_direction(&arg_str(args, "text")) {
            Some(v) => Value::String(v.into()),
            None => Value::Null,
        }),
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

        other => Err(format!("unknown op '{other}'")),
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
                let _ = writeln!(out, "{}", json!({"ok": false, "error": format!("bad json: {e}")}));
                continue;
            }
        };
        let op = parsed.get("op").and_then(|v| v.as_str()).unwrap_or("").to_string();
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
