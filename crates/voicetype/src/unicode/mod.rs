//! Unicode predicates with the *exact* semantics of the Python original.
//!
//! The original relies on CPython's `unicodedata` module and on the `re`
//! module's Unicode character classes (`\w`, `\s`).  Rust's own Unicode
//! tables move with the compiler version, so the tables are snapshotted from
//! the very database the original used (see `tools/gen_unicode_tables.py`).

pub mod tables;

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization;

fn in_table(table: &[(u32, u32)], cp: u32) -> bool {
    table
        .binary_search_by(|&(lo, hi)| {
            if cp < lo {
                Ordering::Greater
            } else if cp > hi {
                Ordering::Less
            } else {
                Ordering::Equal
            }
        })
        .is_ok()
}

/// True when the character matches Python's `re` `\w` (alphanumeric or `_`).
pub fn is_word(c: char) -> bool {
    in_table(tables::WORD, c as u32)
}

/// True when the character matches Python's `re` `\s` (`str.isspace()`).
pub fn is_space(c: char) -> bool {
    in_table(tables::SPACE, c as u32)
}

/// True when the character matches Python's `str.isalpha()`.
pub fn is_alpha(c: char) -> bool {
    in_table(tables::ALPHA, c as u32)
}

/// True when the character matches Python's `str.isdigit()`.
pub fn is_digit(c: char) -> bool {
    in_table(tables::DIGIT, c as u32)
}

/// True when the character matches Python's `str.isdecimal()`.
pub fn is_decimal(c: char) -> bool {
    in_table(tables::DECIMAL, c as u32)
}

/// True when the character matches Python's `str.isnumeric()`.
pub fn is_numeric(c: char) -> bool {
    in_table(tables::NUMERIC, c as u32)
}

/// True when the character has a non-zero combining class (`unicodedata.combining`).
pub fn has_combining(c: char) -> bool {
    in_table(tables::COMBINING, c as u32)
}

/// True when the character is strongly left-to-right (bidi class `L`).
pub fn is_bidi_ltr(c: char) -> bool {
    in_table(tables::BIDI_LTR, c as u32)
}

/// True when the character is strongly right-to-left (bidi class `R` or `AL`).
pub fn is_bidi_rtl(c: char) -> bool {
    in_table(tables::BIDI_RTL, c as u32)
}

/// The NFKC normalisation of `text` (Python's `unicodedata.normalize("NFKC", …)`).
pub fn nfkc(text: &str) -> String {
    text.nfkc().collect()
}

/// True when the character is whitespace in Python's sense (`str.isspace()`).
///
/// Rust's `char::is_whitespace` follows the Unicode `White_Space` property,
/// which lacks the four ASCII separators U+001C..U+001F that Python's
/// `str.isspace()` accepts.
pub fn is_py_space(c: char) -> bool {
    is_space(c)
}

/// Split on Python's `str.split()` semantics: runs of whitespace, no empty items.
pub fn py_split(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut seg_start: Option<usize> = None;
    let mut seg_end = 0usize;
    for (idx, c) in text.char_indices() {
        if is_space(c) {
            if let Some(start) = seg_start.take() {
                out.push(&text[start..idx]);
            }
        } else {
            if seg_start.is_none() {
                seg_start = Some(idx);
            }
            seg_end = idx + c.len_utf8();
        }
    }
    if let Some(start) = seg_start {
        out.push(&text[start..seg_end]);
    }
    out
}

/// Python's `str.strip()`: strips Unicode whitespace from both ends.
pub fn py_strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Python's `str.lstrip()`.
pub fn py_lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// Python's `str.rstrip()`.
pub fn py_rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}
