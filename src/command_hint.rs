/// Explicit aliases for anticipated command mistakes; unknown input is never guessed.
const COMMAND_HINTS: &[(&str, &str)] = &[
    ("publish", "barrel release create"),
    ("push", "barrel release create"),
    ("create", "barrel release create"),
    ("register", "barrel release create"),
];

/// Suggests a command only when the input matches a known mistake.
#[must_use]
pub fn command_hint(invalid: &str) -> Option<&'static str> {
    COMMAND_HINTS
        .iter()
        .find(|(wrong, _)| *wrong == invalid)
        .map(|(_, right)| *right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_hint_recognizes_anticipated_wrong_commands() {
        assert_eq!(command_hint("publish"), Some("barrel release create"));
        assert_eq!(command_hint("push"), Some("barrel release create"));
    }

    #[test]
    fn command_hint_returns_none_for_anything_not_anticipated() {
        assert_eq!(command_hint("frobnicate"), None);
    }
}
