//! The configuration of VoiceType.
//!
//! The port differs from the original in two places, and they are pinned
//! here so nobody loses them by accident:
//!
//! * the default provider is `chatgpt` — the user's own ChatGPT sign-in,
//!   no API key;
//! * there is a `[stt.chatgpt]` section of its own.

use voicetype::config::{self, Config};

fn default_config() -> Config {
    config::parse_config(&std::collections::BTreeMap::new()).expect("the default configuration")
}

#[test]
fn chatgpt_is_the_default_provider() {
    let cfg = default_config();
    assert_eq!(cfg.stt.provider, "chatgpt");
}

#[test]
fn the_language_of_the_chatgpt_backend_is_empty_by_default() {
    let cfg = default_config();
    assert_eq!(cfg.stt.chatgpt.language, "");
}

#[test]
fn the_sample_configuration_names_chatgpt() {
    assert!(config::SAMPLE_CONFIG.contains("provider = \"chatgpt\""));
    assert!(config::SAMPLE_CONFIG.contains("[stt.chatgpt]"));
}

#[test]
fn the_sample_configuration_is_the_default_configuration() {
    let table: toml::Table = config::SAMPLE_CONFIG
        .parse()
        .expect("the sample configuration");
    let mut map: std::collections::BTreeMap<String, config::Value> =
        std::collections::BTreeMap::new();
    for (key, value) in table {
        map.insert(key, to_config_value(&value));
    }
    let parsed = config::parse_config(&map).expect("the sample configuration");
    assert_eq!(parsed.stt.provider, "chatgpt");
}

fn to_config_value(value: &toml::Value) -> config::Value {
    match value {
        toml::Value::String(s) => config::Value::Str(s.clone()),
        toml::Value::Integer(i) => config::Value::Int(*i),
        toml::Value::Float(f) => config::Value::Float(*f),
        toml::Value::Boolean(b) => config::Value::Bool(*b),
        toml::Value::Datetime(d) => config::Value::Str(d.to_string()),
        toml::Value::Array(items) => {
            config::Value::Array(items.iter().map(to_config_value).collect())
        }
        toml::Value::Table(map) => config::Value::Table(
            map.iter()
                .map(|(k, v)| (k.clone(), to_config_value(v)))
                .collect(),
        ),
    }
}
