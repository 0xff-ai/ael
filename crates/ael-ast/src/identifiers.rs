//! Grammar-neutral identifier token extraction for mixed-owner import attribution.

use std::collections::BTreeSet;
use std::path::Path;

use crate::LineSpan;
use crate::core::registry::Registry;
use crate::query::{NodeExt, parse_tree};

fn is_quoted_literal(text: &str) -> bool {
    let bytes = text.trim().as_bytes();
    let Some(&quote) = bytes.first() else {
        return false;
    };
    if bytes.len() < 2 || bytes.last() != Some(&quote) || !matches!(quote, b'"' | b'\'' | b'`') {
        return false;
    }
    if quote == b'`' && text.contains("${") {
        return false;
    }
    let delim_len = if quote != b'`'
        && bytes.len() >= 6
        && bytes[..3] == [quote; 3]
        && bytes[bytes.len() - 3..] == [quote; 3]
    {
        3
    } else {
        1
    };
    let mut i = delim_len;
    let end = bytes.len() - delim_len;
    let mut run = 0;
    while i < end {
        let byte = bytes[i];
        if byte == b'\\' {
            i += 2;
            run = 0;
            continue;
        }
        if byte == quote {
            run += 1;
            if run == delim_len {
                return false;
            }
        } else {
            run = 0;
        }
        i += 1;
    }
    true
}

fn is_identifier_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !token.as_bytes()[0].is_ascii_digit()
}

/// Extract identifier tokens referenced by each declaration line range in `source`.
///
/// The walker is grammar-neutral: it relies on the owning pack's comment and hidden-literal
/// kinds plus generic quote detection for string/character literal subtrees. Returns `None`
/// when no language pack recognizes `path` or Tree-sitter produces no syntax tree.
pub fn declaration_identifiers(
    registry: &Registry,
    path: &str,
    source: &str,
    ranges: &[LineSpan],
) -> Option<Vec<BTreeSet<String>>> {
    if ranges.is_empty() {
        return Some(Vec::new());
    }
    let path_ref = Path::new(path);
    let grammar = registry.grammar_for_path(path_ref)?;
    let syntax = registry.syntax_for_path(path_ref)?;
    let tree = parse_tree(&grammar, source)?;
    let mut per_range = vec![BTreeSet::new(); ranges.len()];
    tree.root_node().walk_preorder(|node| {
        let kind = node.kind();
        if syntax.comment_kinds.contains(&kind) || syntax.hidden_literal_kinds.contains(&kind) {
            return false;
        }
        let text = node.text(source);
        if is_quoted_literal(text) {
            return false;
        }
        if node.child_count() == 0 {
            let token = text.trim();
            if is_identifier_token(token) {
                let line = node.start_position().row + 1;
                for (range, set) in ranges.iter().zip(&mut per_range) {
                    if range.start_line() <= line && line <= range.end_line() {
                        set.insert(token.to_owned());
                    }
                }
            }
            return false;
        }
        true
    });
    Some(per_range)
}
