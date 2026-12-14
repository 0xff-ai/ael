use ael_ast::{FieldInfo, extract_type_fields};
use std::path::Path;

#[test]
fn object_aliases_keep_nested_types_and_reject_ambiguous_names() {
    let path = Path::new("order.ts");
    let source = "export type Order = { readonly item?: { id: string } | null }";
    assert_eq!(
        extract_type_fields(path, source, "Order"),
        Some(vec![FieldInfo {
            name: "item",
            ty: "{ id: string } | null"
        }])
    );
    assert_eq!(extract_type_fields(path, &source.repeat(2), "Order"), None);
    assert_eq!(
        extract_type_fields(path, "type Order = Imported", "Order"),
        None
    );
}
