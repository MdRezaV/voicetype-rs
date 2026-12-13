//! Optional spoken commands.  Only applied when the *whole* utterance is a command,
//! so ordinary sentences containing e.g. «نقطه» are untouched.

/// phrase → text to inject ("" means: inject nothing).
pub const COMMANDS: [(&str, &str); 15] = [
    ("خط جدید", "\n"),
    ("سطر جدید", "\n"),
    ("پاراگراف جدید", "\n\n"),
    ("نقطه", "."),
    ("ویرگول", "،"),
    ("علامت سوال", "؟"),
    ("علامت سؤال", "؟"),
    ("علامت تعجب", "!"),
    ("دو نقطه", ":"),
    ("پاک کن", ""),
    ("new line", "\n"),
    ("new paragraph", "\n\n"),
    ("period", "."),
    ("comma", ","),
    ("question mark", "?"),
];

/// The command the whole utterance asks for, if any.
pub fn match_command(text: &str) -> Option<&'static str> {
    let stripped = text
        .trim()
        .trim_matches(|c| matches!(c, '.' | '،' | '!' | '؟' | '?'));
    let key = crate::unicode::py_split(&stripped.to_lowercase()).join(" ");
    COMMANDS
        .iter()
        .find(|(phrase, _)| *phrase == key)
        .map(|(_, value)| *value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_recognised() {
        assert_eq!(match_command("new line"), Some("\n"));
        assert_eq!(match_command("New Line."), Some("\n"));
        assert_eq!(match_command("نقطه"), Some("."));
    }

    #[test]
    fn a_sentence_is_not_a_command() {
        assert_eq!(match_command("این نقطه مهم است"), None);
        assert_eq!(match_command(""), None);
    }

    #[test]
    fn the_clear_command_injects_nothing() {
        assert_eq!(match_command("پاک کن"), Some(""));
    }
}
