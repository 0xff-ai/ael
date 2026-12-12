//! POSIX shell quoting for the continuation commands `scan` and `reconcile` emit.

/// Quote one argument for a POSIX shell command line.
///
/// A token made only of characters the shell reads literally is emitted unchanged, so a command for
/// ordinary paths, components, and names reads exactly as it did before quoting was applied.
/// Anything else — spaces, `$`, `*`, quotes — is single-quoted, which suppresses every expansion
/// inside it; an embedded single quote is closed, escaped, and reopened (`'\''`).
#[must_use]
pub(crate) fn quote(value: &str) -> String {
    if is_literal(value) {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Whether a shell would pass `value` through as written (and never as empty, which still needs `''`).
fn is_literal(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '-' | '.' | '/' | ':' | '@' | '%' | '+' | '=' | ',')
        })
}

#[cfg(test)]
mod tests {
    use super::quote;

    #[test]
    fn literal_tokens_stay_unquoted() {
        for value in [
            "src/routes",
            "component-1",
            "./crates/ael-engine/src/lib.rs",
            "a.b_c:d@e%f+g=h,i",
            "v1.2.3",
        ] {
            assert_eq!(quote(value), value);
        }
    }

    #[test]
    fn tokens_a_shell_would_interpret_are_single_quoted() {
        for (value, expected) in [
            ("dir with space", "'dir with space'"),
            ("$HOME", "'$HOME'"),
            ("a*b", "'a*b'"),
            ("`id`", "'`id`'"),
            ("a;b", "'a;b'"),
            ("", "''"),
            ("it's", r"'it'\''s'"),
        ] {
            assert_eq!(quote(value), expected, "{value:?}");
        }
    }
}
