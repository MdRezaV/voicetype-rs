//! User replacements: literal text by default, regex when the key starts with `re:`.

use regex::Regex;

use crate::config::ConfigError;

pub const MAX_PATTERN_LEN: usize = 200;

/// A compiled replacement rule.
#[derive(Debug, Clone)]
pub struct ReplacementRule {
    pattern: Regex,
    value: String,
    is_regex: bool,
}

/// `\((?:[^()\\]|\\.)*[+*](?:[^()\\]|\\.)*\)[+*{]` — the `(a+)+` shape that
/// makes a regex blow up.
fn has_nested_quantifier(pattern: &str) -> bool {
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '(' {
            continue;
        }
        // Look for `( ... )+` / `( ... )*` / `( ... ){` with a quantifier inside.
        let mut depth = 1usize;
        let mut inner_quantifier = false;
        let mut escaped = false;
        let mut body = String::new();
        while let Some(c) = chars.next() {
            if escaped {
                escaped = false;
                body.push(c);
                continue;
            }
            match c {
                '\\' => {
                    escaped = true;
                    body.push(c);
                    continue;
                }
                '(' => {
                    depth += 1;
                }
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            body.push(c);
            if depth == 1 && (c == '+' || c == '*') {
                inner_quantifier = true;
            }
        }
        if !inner_quantifier {
            continue;
        }
        // The closing bracket must be followed by a quantifier.
        match chars.peek() {
            Some('+') | Some('*') | Some('{') => return true,
            _ => {}
        }
    }
    false
}

/// Compile the user's replacement rules.
pub fn compile_replacements(
    pairs: &[(String, String)],
) -> Result<Vec<ReplacementRule>, ConfigError> {
    let mut out = Vec::with_capacity(pairs.len());
    for (key, value) in pairs {
        if let Some(pattern) = key.strip_prefix("re:") {
            if pattern.len() > MAX_PATTERN_LEN || has_nested_quantifier(pattern) {
                return Err(ConfigError(format!(
                    "config: regex replacement '{key}' is too long or has nested quantifiers"
                )));
            }
            match Regex::new(pattern) {
                Ok(regex) => out.push(ReplacementRule {
                    pattern: regex,
                    value: value.clone(),
                    is_regex: true,
                }),
                Err(e) => {
                    return Err(ConfigError(format!(
                        "config: invalid regex replacement '{key}': {e}"
                    )))
                }
            }
        } else {
            let regex = Regex::new(&regex::escape(key)).map_err(|e| {
                ConfigError(format!("config: invalid replacement '{key}': {e}"))
            })?;
            out.push(ReplacementRule {
                pattern: regex,
                value: value.clone(),
                is_regex: false,
            });
        }
    }
    Ok(out)
}

/// Apply the rules to `text`.
pub fn apply_replacements(
    text: &str,
    rules: &[ReplacementRule],
) -> Result<String, String> {
    let mut text = text.to_string();
    for rule in rules {
        text = if rule.is_regex {
            sub_with_template(&rule.pattern, &text, &rule.value)?
        } else {
            // A literal rule: the original escapes the backslashes of the
            // replacement and lets `re.sub` expand them again, which yields
            // the value verbatim.
            rule.pattern
                .replace_all(&text, rule.value.as_str())
                .into_owned()
        };
    }
    Ok(text)
}

/// `re.sub` with Python's replacement-template syntax.
fn sub_with_template(pattern: &Regex, text: &str, template: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for caps in pattern.captures_iter(text) {
        let whole = caps.get(0).expect("group 0 always matches");
        out.push_str(&text[last..whole.start()]);
        out.push_str(&super::template::expand(template, &caps)?);
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_rule_replaces_every_occurrence() {
        let rules = compile_replacements(&[("سلام".into(), "درود".into())]).unwrap();
        assert_eq!(
            apply_replacements("سلام دنیا، سلام", &rules).unwrap(),
            "درود دنیا، درود"
        );
    }

    #[test]
    fn a_regex_rule_uses_the_capture_groups() {
        let rules = compile_replacements(&[("re:(\\w+)".into(), "[\\1]".into())]).unwrap();
        assert_eq!(apply_replacements("abc def", &rules).unwrap(), "[abc] [def]");
    }

    #[test]
    fn a_nested_quantifier_is_refused() {
        let err = compile_replacements(&[("re:(a+)+".into(), "x".into())]).unwrap_err();
        assert!(err.0.contains("nested quantifiers"));
    }

    #[test]
    fn a_long_pattern_is_refused() {
        let long = "a".repeat(201);
        let err = compile_replacements(&[("re:".to_string() + &long, "x".into())]).unwrap_err();
        assert!(err.0.contains("too long"));
    }

    #[test]
    fn a_backslash_in_a_literal_value_survives() {
        let rules = compile_replacements(&[("x".into(), "a\\b".into())]).unwrap();
        assert_eq!(apply_replacements("x", &rules).unwrap(), "a\\b");
    }
}
