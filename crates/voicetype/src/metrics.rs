//! WER / CER for benchmarking STT providers.

use crate::unicode::{has_combining, is_space, is_word, nfkc, py_split};

/// The zero-width non-joiner.
pub const ZWNJ: &str = "\u{200c}";

/// Arabic letters that are written differently in Persian.
const AR_TO_FA: [(char, char); 5] = [
    ('\u{064a}', '\u{06cc}'), // ي → ی
    ('\u{0643}', '\u{06a9}'), // ك → ک
    ('\u{06c0}', '\u{0647}'), // ۀ → ه
    ('\u{0623}', '\u{0627}'), // أ → ا
    ('\u{0625}', '\u{0627}'), // إ → ا
];

/// Normalize for comparison: NFKC, Arabic→Persian letters, drop
/// punctuation/diacritics, lowercase.
pub fn normalize(text: &str) -> String {
    let mut text = nfkc(text);
    text = text
        .chars()
        .map(|c| match AR_TO_FA.iter().find(|(from, _)| *from == c) {
            Some((_, to)) => *to,
            None => c,
        })
        .collect();
    text = text.replace(ZWNJ, " ");

    // Drop the combining marks.
    let mut stripped = String::with_capacity(text.len());
    for c in text.chars() {
        if !has_combining(c) {
            stripped.push(c);
        }
    }

    // `[^\w\s]` → " " (the original's `_PUNCT.sub`).
    let mut puncted = String::with_capacity(stripped.len());
    for c in stripped.chars() {
        if is_word(c) || is_space(c) {
            puncted.push(c);
        } else {
            puncted.push(' ');
        }
    }

    py_split(&puncted.to_lowercase()).join(" ")
}

fn edit_distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = Vec::with_capacity(b.len() + 1);
        cur.push(i + 1);
        for (j, y) in b.iter().enumerate() {
            let cost = usize::from(x != y);
            cur.push(std::cmp::min(
                std::cmp::min(prev[j + 1] + 1, cur[j] + 1),
                prev[j] + cost,
            ));
        }
        prev = cur;
    }
    prev[prev.len() - 1]
}

/// The word error rate of `hyp` against `ref`.
pub fn wer(ref_: &str, hyp: &str) -> f64 {
    let norm_ref = normalize(ref_);
    let norm_hyp = normalize(hyp);
    let r = py_split(&norm_ref);
    let h = py_split(&norm_hyp);
    if r.is_empty() {
        return if h.is_empty() { 0.0 } else { 1.0 };
    }
    edit_distance(&r, &h) as f64 / r.len() as f64
}

/// The character error rate of `hyp` against `ref`.
pub fn cer(ref_: &str, hyp: &str) -> f64 {
    let norm_ref = normalize(ref_).replace(' ', "");
    let norm_hyp = normalize(hyp).replace(' ', "");
    let r: Vec<char> = norm_ref.chars().collect();
    let h: Vec<char> = norm_hyp.chars().collect();
    if r.is_empty() {
        return if h.is_empty() { 0.0 } else { 1.0 };
    }
    edit_distance(&r, &h) as f64 / r.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_drops_punctuation_and_case() {
        assert_eq!(normalize("سلام، حال شما چطور است؟"), "سلام حال شما چطور است");
        assert_eq!(normalize("Hello, World!"), "hello world");
    }

    #[test]
    fn normalize_maps_arabic_letters() {
        assert_eq!(normalize("كتاب"), "کتاب");
    }

    #[test]
    fn wer_is_zero_for_identical_text() {
        assert_eq!(wer("سلام دنیا", "سلام دنیا"), 0.0);
    }

    #[test]
    fn wer_counts_substitutions() {
        assert!((wer("a b c", "a x c") - 1.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn wer_of_empty_reference() {
        assert_eq!(wer("", ""), 0.0);
        assert_eq!(wer("", "x"), 1.0);
    }
}
