//! Python's `re` replacement-template semantics.
//!
//! The original feeds the replacement of a user rule straight into
//! `re.sub`, which interprets `\1`, `\g<name>`, `\\` and friends.  Rust's
//! `regex` crate uses `$1` instead, so the template is expanded here with
//! Python's rules to keep the behaviour identical.

use regex::Captures;

/// Expand a Python replacement template against a match.
pub fn expand(template: &str, caps: &Captures<'_>) -> Result<String, String> {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::with_capacity(template.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c != '\\' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            return Err("bad escape (end of pattern)".to_string());
        }
        let esc = chars[i];
        match esc {
            '\\' => {
                out.push('\\');
                i += 1;
            }
            'g' => {
                i += 1;
                if i >= chars.len() || chars[i] != '<' {
                    return Err("missing < for group name".to_string());
                }
                i += 1;
                let start = i;
                while i < chars.len() && chars[i] != '>' {
                    i += 1;
                }
                if i >= chars.len() {
                    return Err("missing >, unterminated name".to_string());
                }
                let name: String = chars[start..i].iter().collect();
                i += 1;
                match caps.name(&name) {
                    Some(m) => out.push_str(m.as_str()),
                    None => return Err(format!("no such group: {name}")),
                }
            }
            '0'..='9' => {
                // Up to two digits are a group reference; three or more are
                // an octal escape.
                let start = i;
                while i < chars.len() && chars[i].is_ascii_digit() && i - start < 2 {
                    i += 1;
                }
                let mut digits: String = chars[start..i].iter().collect();
                if i < chars.len() && chars[i].is_ascii_digit() {
                    // octal escape
                    while i < chars.len() && chars[i].is_ascii_digit() && digits.len() < 3 {
                        digits.push(chars[i]);
                        i += 1;
                    }
                    let value = u32::from_str_radix(&digits, 8).map_err(|_| {
                        format!("bad escape \\{digits} at position {}", start - 1)
                    })?;
                    out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                    continue;
                }
                let number: usize = digits.parse().unwrap_or(0);
                if number == 0 {
                    let value = u32::from_str_radix(&digits, 8).unwrap_or(0);
                    out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                    continue;
                }
                match caps.get(number) {
                    Some(m) => out.push_str(m.as_str()),
                    None => {
                        return Err(format!(
                            "invalid group reference {number} at position {}",
                            start - 1
                        ))
                    }
                }
            }
            'a' => {
                out.push('\u{07}');
                i += 1;
            }
            'b' => {
                out.push('\u{08}');
                i += 1;
            }
            'f' => {
                out.push('\u{0c}');
                i += 1;
            }
            'n' => {
                out.push('\n');
                i += 1;
            }
            'r' => {
                out.push('\r');
                i += 1;
            }
            't' => {
                out.push('\t');
                i += 1;
            }
            'v' => {
                out.push('\u{0b}');
                i += 1;
            }
            'x' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i].is_ascii_hexdigit() && i - start < 2 {
                    i += 1;
                }
                let hex: String = chars[start..i].iter().collect();
                let value = u32::from_str_radix(&hex, 16)
                    .map_err(|_| format!("incomplete escape \\x{hex} at position {start}"))?;
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
            }
            'u' => {
                i += 1;
                let start = i;
                while i < chars.len() && chars[i].is_ascii_hexdigit() && i - start < 4 {
                    i += 1;
                }
                let hex: String = chars[start..i].iter().collect();
                let value = u32::from_str_radix(&hex, 16)
                    .map_err(|_| format!("incomplete escape \\u{hex} at position {start}"))?;
                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
            }
            'N' => {
                return Err("bad escape \\N at position 0".to_string());
            }
            other => {
                return Err(format!("bad escape \\{other} at position {}", i - 1));
            }
        }
    }
    Ok(out)
}
