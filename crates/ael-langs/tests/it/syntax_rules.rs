use std::path::Path;

use ael_testkit::fixture_str;
use rstest::rstest;

fn label_hash(file: &str, tag: &str, src: &str) -> String {
    ael_langs::builtins()
        .extract_labels(Path::new(file), src)
        .into_iter()
        .find(|l| l.tag == tag)
        .and_then(|l| l.scope_hash)
        .expect("scoped label hash")
}

#[rstest]
#[case(
    "sample.rs",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_1/before.rs"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_1/after.rs")
)]
#[case(
    "sample.ts",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_2/before.ts"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_2/after.ts")
)]
#[case(
    "sample.go",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_3/before.go"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_3/after.go")
)]
#[case(
    "sample.luau",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_4/before.luau"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_4/after.luau")
)]
#[case(
    "sample.java",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_5/before.java"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_5/after.java")
)]
#[case(
    "sample.cs",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_6/before.cs"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_6/after.cs")
)]
#[case(
    "sample.gd",
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_7/before.gd"),
    fixture_str!("syntax_rules/nested_anonymous_callable_label_prefers_enclosing_named_scope/case_7/after.gd")
)]
fn nested_anonymous_callable_label_prefers_enclosing_named_scope(
    #[case] file: &str,
    #[case] before: &str,
    #[case] after: &str,
) {
    assert_ne!(
        label_hash(file, "inner", before),
        label_hash(file, "inner", after)
    );
}

#[rstest]
#[case(
    "sample.rs",
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_1/base.rs"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_1/sibling_changed.rs"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_1/body_changed.rs")
)]
#[case(
    "sample.ts",
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_2/base.ts"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_2/sibling_changed.ts"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_2/body_changed.ts")
)]
#[case(
    "sample.go",
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_3/base.go"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_3/sibling_changed.go"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_3/body_changed.go")
)]
#[case(
    "sample.luau",
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_4/base.luau"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_4/sibling_changed.luau"),
    fixture_str!("syntax_rules/standalone_anonymous_callable_label_scopes_to_itself/case_4/body_changed.luau")
)]
fn standalone_anonymous_callable_label_scopes_to_itself(
    #[case] file: &str,
    #[case] base: &str,
    #[case] sibling_changed: &str,
    #[case] body_changed: &str,
) {
    let base_hash = label_hash(file, "anon", base);
    assert_eq!(base_hash, label_hash(file, "anon", sibling_changed));
    assert_ne!(base_hash, label_hash(file, "anon", body_changed));
}
