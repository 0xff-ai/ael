//! Markdown fragments shared by documentation and scan metadata.
use itertools::Itertools as _;
use std::fmt;

/// Escape `text` for one Markdown table cell: pipes are escaped and line breaks become spaces.
#[must_use]
pub fn md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Choose `singular` when `count == 1`, otherwise `plural`.
#[must_use]
pub const fn plural_noun<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

/// Join items as inline code, separated by commas.
pub fn code_list<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    items
        .into_iter()
        .format_with(", ", |item, f| f(&format_args!("`{item}`")))
        .to_string()
}
