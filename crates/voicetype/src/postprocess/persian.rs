//! Persian text normalization: ZWNJ, digits, punctuation.
//!
//! The original uses regexes with look-around; the same patterns are applied
//! here by hand, so that the word boundary uses the *Python* definition of
//! `\w` (see `crate::unicode`) and the behaviour is identical.

use crate::unicode::{is_decimal, is_word};

/// The zero-width non-joiner.
pub const ZWNJ: &str = "\u{200c}";
const ZWNJ_CHAR: char = '\u{200c}';

/// The Persian block of the Unicode table.
fn is_persian_letter(c: char) -> bool {
    ('\u{0600}'..='\u{06ff}').contains(&c)
}

/// True when the text holds a Persian letter.
pub fn has_persian(text: &str) -> bool {
    text.chars().any(is_persian_letter)
}

/// True when the character may not sit directly next to a word.
fn is_word_boundary(c: char) -> bool {
    is_word(c) || c == ZWNJ_CHAR
}

/// The suffixes the original joins with a half-space.
const SUFFIXES: [&str; 11] = [
    "ها", "های", "هایی", "ترین", "تری", "ام", "ات", "اش", "مان", "تان", "شان",
];

/// The comparative suffix, joined on its own.
const TAR: [&str; 1] = ["تر"];

/// Words that look like suffixes but are real words when separate.
const NO_JOIN_BEFORE: [&str; 7] = ["من", "تو", "او", "ما", "شما", "آنها", "اینها"];

/// The last whitespace-separated token of `text`.
fn last_token(text: &str) -> String {
    crate::unicode::py_split(text)
        .last()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Replace every match of `finder` in `text`.
///
/// `finder` receives the character slice and the index of the match start and
/// returns the end index and the replacement text.
fn sub<F>(text: &str, mut finder: F) -> String
where
    F: FnMut(&[char], usize, &str) -> Option<(usize, String)>,
{
    let chars: Vec<char> = text.chars().collect();
    // The byte offset of every character, so the replacement can slice the
    // original string.
    let mut offsets: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut byte = 0usize;
    for c in &chars {
        offsets.push(byte);
        byte += c.len_utf8();
    }
    offsets.push(byte);

    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if let Some((end, replacement)) = finder(&chars, i, text) {
            out.push_str(&replacement);
            i = end;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Insert half-spaces: می‌شود، کتاب‌ها، بزرگ‌تر.
pub fn normalize_zwnj(text: &str) -> String {
    let text = mi_prefix_sub(text);
    let text = suffix_sub(&text);
    tar_sub(&text)
}

/// `"می "` / `"نمی "` + verb → half-space (only when followed by a Persian letter).
fn mi_prefix_sub(text: &str) -> String {
    const PREFIXES: [&str; 2] = ["نمی", "می"];
    sub(text, |chars, i, _whole| {
        // The left boundary: `(?<![\w\u200c])`.
        if i > 0 && is_word_boundary(chars[i - 1]) {
            return None;
        }
        for prefix in PREFIXES {
            let p: Vec<char> = prefix.chars().collect();
            if i + p.len() > chars.len() || chars[i..i + p.len()] != p[..] {
                continue;
            }
            let mut j = i + p.len();
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j == i + p.len() {
                continue; // the ` +` needs at least one space
            }
            if j < chars.len() && is_persian_letter(chars[j]) {
                let mut replacement = String::from(prefix);
                replacement.push_str(ZWNJ);
                return Some((j, replacement));
            }
        }
        None
    })
}

/// The plural / comparative suffixes written as separate words.
fn suffix_sub(text: &str) -> String {
    sub(text, |chars, i, whole| {
        if chars[i] != ' ' {
            return None;
        }
        if i == 0 || !is_persian_letter(chars[i - 1]) {
            return None;
        }
        let mut j = i;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        for suffix in SUFFIXES {
            let s: Vec<char> = suffix.chars().collect();
            if j + s.len() > chars.len() || chars[j..j + s.len()] != s[..] {
                continue;
            }
            let end = j + s.len();
            if end < chars.len() && is_word_boundary(chars[end]) {
                continue; // the right boundary fails: try the next alternative
            }
            let before = last_token(&whole[..byte_of(whole, i)]);
            if NO_JOIN_BEFORE.contains(&before.as_str()) {
                // The match is kept as it is.
                let replacement: String = chars[i..end].iter().collect();
                return Some((end, replacement));
            }
            return Some((end, format!("{ZWNJ}{suffix}")));
        }
        None
    })
}

/// The comparative suffix on its own.
fn tar_sub(text: &str) -> String {
    sub(text, |chars, i, whole| {
        if chars[i] != ' ' {
            return None;
        }
        if i == 0 || !is_persian_letter(chars[i - 1]) {
            return None;
        }
        let mut j = i;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        for suffix in TAR {
            let s: Vec<char> = suffix.chars().collect();
            if j + s.len() > chars.len() || chars[j..j + s.len()] != s[..] {
                continue;
            }
            let end = j + s.len();
            if end < chars.len() && is_word_boundary(chars[end]) {
                continue;
            }
            let before = last_token(&whole[..byte_of(whole, i)]);
            if NO_JOIN_BEFORE.contains(&before.as_str()) {
                let replacement: String = chars[i..end].iter().collect();
                return Some((end, replacement));
            }
            return Some((end, format!("{ZWNJ}{suffix}")));
        }
        None
    })
}

/// The byte offset of the character at index `char_index`.
fn byte_of(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

/// Convert the digits of `text`; `target` is "keep", "latin" or "persian".
pub fn convert_digits(text: &str, target: &str) -> String {
    match target {
        "keep" => text.to_string(),
        "latin" => text
            .chars()
            .map(|c| match c {
                '\u{06f0}'..='\u{06f9}' => char::from_u32(c as u32 - 0x06f0 + 0x30).unwrap_or(c),
                '\u{0660}'..='\u{0669}' => char::from_u32(c as u32 - 0x0660 + 0x30).unwrap_or(c),
                other => other,
            })
            .collect(),
        "persian" => text
            .chars()
            .map(|c| match c {
                '0'..='9' => char::from_u32(c as u32 - 0x30 + 0x06f0).unwrap_or(c),
                '\u{0660}'..='\u{0669}' => char::from_u32(c as u32 - 0x0660 + 0x06f0).unwrap_or(c),
                other => other,
            })
            .collect(),
        _ => text.to_string(),
    }
}

/// Use ، ؛ ؟ in Persian text (only if the text contains Persian letters).
pub fn persian_punctuation(text: &str) -> String {
    if !has_persian(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        match c {
            ',' => {
                let before_digit = i > 0 && is_decimal(chars[i - 1]);
                let after_digit = i + 1 < chars.len() && is_decimal(chars[i + 1]);
                out.push(if before_digit || after_digit {
                    ','
                } else {
                    '،'
                });
            }
            '?' => out.push('؟'),
            ';' => out.push('؛'),
            other => out.push(*other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mi_prefix_gets_a_half_space() {
        assert_eq!(normalize_zwnj("می شود"), "می\u{200c}شود");
        assert_eq!(normalize_zwnj("نمی روم"), "نمی\u{200c}روم");
    }

    #[test]
    fn the_verb_must_be_a_persian_letter() {
        // "شد" starts with a Persian letter, so it is joined as well.
        assert_eq!(normalize_zwnj("می شد"), "می\u{200c}شد");
        // A Latin word after "می" is left alone.
        assert_eq!(normalize_zwnj("می test"), "می test");
    }

    #[test]
    fn suffixes_get_a_half_space() {
        assert_eq!(normalize_zwnj("کتاب ها"), "کتاب\u{200c}ها");
        assert_eq!(normalize_zwnj("بزرگ تر"), "بزرگ\u{200c}تر");
    }

    #[test]
    fn a_pronoun_is_left_alone() {
        assert_eq!(normalize_zwnj("من ها"), "من ها");
    }

    #[test]
    fn digits_convert() {
        assert_eq!(convert_digits("۱۲۳", "latin"), "123");
        assert_eq!(convert_digits("123", "persian"), "۱۲۳");
        assert_eq!(convert_digits("۱۲۳", "keep"), "۱۲۳");
    }

    #[test]
    fn punctuation_follows_the_language() {
        assert_eq!(persian_punctuation("سلام، خوب؟"), "سلام، خوب؟");
        assert_eq!(persian_punctuation("hello, ok?"), "hello, ok?");
        assert_eq!(persian_punctuation("3,500"), "3,500");
    }
}
