//! English technical terms: Persian transliteration ↔ canonical Latin spelling.
//!
//! Every entry maps *both* the Persian transliterations and any-case Latin
//! spelling to one canonical form.

use crate::unicode::is_word;

const ZWNJ_CHAR: char = '\u{200c}';

/// canonical → Persian transliterations (the Latin spelling is matched case-insensitively).
pub const TERMS: [(&str, &[&str]); 44] = [
    ("Python", &["پایتون", "پایسون"]),
    ("Linux", &["لینوکس", "لینکس"]),
    ("Qt", &["کیوتی", "کیو تی"]),
    ("Wayland", &["ویلند", "وی‌لند"]),
    ("KDE", &["کی دی ای"]),
    ("GitHub", &["گیت‌هاب", "گیت هاب", "گیتهاب"]),
    ("Git", &["گیت"]),
    ("GitLab", &["گیت‌لب", "گیت لب"]),
    ("Docker", &["داکر", "دوکر"]),
    ("JavaScript", &["جاوااسکریپت", "جاوا اسکریپت"]),
    ("TypeScript", &["تایپ‌اسکریپت", "تایپ اسکریپت"]),
    ("Java", &["جاوا"]),
    ("React", &["ریکت"]),
    ("Django", &["جنگو"]),
    ("Flask", &["فلسک"]),
    ("API", &["ای پی آی", "ایپیآی"]),
    ("JSON", &["جیسون"]),
    ("HTML", &["اچ تی ام ال"]),
    ("CSS", &["سی اس اس"]),
    ("SQL", &["اس کیو ال", "سیکوال"]),
    ("PostgreSQL", &["پستگرس", "پوستگرس"]),
    ("Redis", &["ردیس"]),
    ("Nginx", &["انجین‌اکس", "انجینیکس"]),
    ("Windows", &["ویندوز"]),
    ("Android", &["اندروید"]),
    ("Chrome", &["کروم"]),
    ("Firefox", &["فایرفاکس"]),
    ("Telegram", &["تلگرام"]),
    ("WhatsApp", &["واتساپ", "واتس‌اپ"]),
    ("Google", &["گوگل"]),
    ("OpenAI", &["اوپن ای آی"]),
    ("ChatGPT", &["چت جی پی تی", "چت‌جی‌پی‌تی"]),
    ("Claude", &["کلود"]),
    ("Bluetooth", &["بلوتوث"]),
    ("Wi-Fi", &["وای‌فای", "وای فای"]),
    ("USB", &["یو اس بی"]),
    ("GPU", &["جی پی یو"]),
    ("CPU", &["سی پی یو"]),
    ("Arch", &["آرچ"]),
    ("Ubuntu", &["اوبونتو"]),
    ("VS Code", &["وی اس کد"]),
    ("PyCharm", &["پای‌چارم", "پایچارم"]),
    ("Vosk", &["ووسک"]),
    ("Whisper", &["ویسپر"]),
];

/// One compiled rule: the alternatives and the canonical spelling they map to.
struct Rule {
    alternatives: Vec<String>,
    canonical: String,
    ignore_case: bool,
}

fn is_word_boundary(c: char) -> bool {
    is_word(c) || c == ZWNJ_CHAR
}

/// The simple lowercase mapping, like CPython's `lower_unicode`.
fn simple_lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The simple uppercase mapping, like CPython's `upper_unicode`.
fn simple_upper(c: char) -> char {
    let mut it = c.to_uppercase();
    let first = it.next().unwrap_or(c);
    if it.next().is_some() {
        c
    } else {
        first
    }
}

fn chars_equal_ignore_case(a: char, b: char) -> bool {
    a == b || simple_lower(a) == simple_lower(b) || simple_upper(a) == simple_upper(b)
}

fn compiled() -> &'static Vec<Rule> {
    use std::sync::OnceLock;
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut rules: Vec<Rule> = Vec::new();
        for (canonical, persian) in TERMS.iter() {
            // Persian forms are exact; the Latin form is case-insensitive.
            // The longest alternatives come first.
            let mut alts: Vec<String> = persian.iter().map(|p| p.to_string()).collect();
            alts.sort_by_key(|a| std::cmp::Reverse(a.chars().count()));
            rules.push(Rule {
                alternatives: alts,
                canonical: (*canonical).to_string(),
                ignore_case: false,
            });
            rules.push(Rule {
                alternatives: vec![(*canonical).to_string()],
                canonical: (*canonical).to_string(),
                ignore_case: true,
            });
        }
        // The longer canonicals come first so "GitHub" wins over "Git".
        rules.sort_by(|a, b| {
            b.canonical
                .chars()
                .count()
                .cmp(&a.canonical.chars().count())
        });
        rules
    })
}

/// The end of the match that starts at `pos`, if the rule matches there.
fn match_at(chars: &[char], pos: usize, rule: &Rule) -> Option<usize> {
    // The left boundary: `(?<![\w\u200c])`.
    if pos > 0 && is_word_boundary(chars[pos - 1]) {
        return None;
    }
    for alternative in &rule.alternatives {
        let alt: Vec<char> = alternative.chars().collect();
        if pos + alt.len() > chars.len() {
            continue;
        }
        let hit = if rule.ignore_case {
            (0..alt.len()).all(|i| chars_equal_ignore_case(chars[pos + i], alt[i]))
        } else {
            chars[pos..pos + alt.len()] == alt[..]
        };
        if !hit {
            continue;
        }
        let end = pos + alt.len();
        // The right boundary: `(?![\w\u200c])`.
        if end < chars.len() && is_word_boundary(chars[end]) {
            continue;
        }
        return Some(end);
    }
    None
}

fn apply_rule(text: &str, rule: &Rule) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if let Some(end) = match_at(&chars, i, rule) {
            out.push_str(&rule.canonical);
            i = end;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Replace every Persian transliteration and every Latin spelling by the
/// canonical form.
pub fn apply_terms(text: &str) -> String {
    let mut out = text.to_string();
    for rule in compiled() {
        out = apply_rule(&out, rule);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persian_transliterations_are_normalised() {
        assert_eq!(
            apply_terms("من با پایتون کار می‌کنم"),
            "من با Python کار می‌کنم"
        );
        assert_eq!(apply_terms("گیت‌هاب"), "GitHub");
    }

    #[test]
    fn latin_spellings_are_case_insensitive() {
        assert_eq!(apply_terms("python and linux"), "Python and Linux");
        assert_eq!(apply_terms("PYTHON"), "Python");
    }

    #[test]
    fn longer_canonicals_win() {
        assert_eq!(apply_terms("GitHub"), "GitHub");
        assert_eq!(apply_terms("Git"), "Git");
    }

    #[test]
    fn a_word_inside_a_word_is_left_alone() {
        assert_eq!(apply_terms("Pythonic"), "Pythonic");
    }
}
