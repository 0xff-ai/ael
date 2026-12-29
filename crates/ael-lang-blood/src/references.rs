use ael_ast::query::NodeExt;
use tree_sitter::Tree;

// The grammar exposes interpolation nodes only in ordinary strings. Keep every byte offset
// by blanking the extra delimiters and text quotes, leaving expressions for the same parser.
pub(super) fn expose_interpolations(tree: &Tree, src: &str) -> Option<String> {
    if !src.contains("\"\"\"") || !src.contains('$') {
        return None;
    }
    let mut rewritten = None;
    tree.root_node().walk_preorder(|node| {
        if node.kind() != "block_string" || !node.text(src).contains('$') {
            return true;
        }
        let bytes = rewritten.get_or_insert_with(|| src.as_bytes().to_vec());
        let mut i = node.start_byte() + 1;
        let mut closing = Vec::new();
        while i + 1 < node.end_byte() {
            match (closing.last().copied(), bytes[i]) {
                (_, b'\\') => i += 1,
                (None | Some(b'"'), b'$') => match bytes[i + 1] {
                    b'$' => i += 1,
                    b'{' => {
                        closing.push(b'}');
                        i += 1;
                    }
                    _ => {}
                },
                (None, b'"') => bytes[i] = b' ',
                (Some(b'}'), b'{') => closing.push(b'}'),
                (Some(b'}'), b'r') => {
                    // Raw strings have matching hash counts and no escapes or interpolation.
                    if let Some(len) = super::raw_string_len(&src[i..node.end_byte()]) {
                        i += len - 1;
                    }
                }
                (Some(b'}'), quote @ (b'"' | b'\'')) => closing.push(quote),
                (Some(end), byte) if end == byte => {
                    closing.pop();
                }
                _ => {}
            }
            i += 1;
        }
        false
    });
    String::from_utf8(rewritten?).ok()
}
