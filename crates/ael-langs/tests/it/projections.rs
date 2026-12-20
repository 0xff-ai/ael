use std::path::Path;

use rstest::rstest;

fn digest(file: &str, source: &str, name: &str) -> String {
    ael_langs::builtins()
        .extract_symbols(Path::new(file), source)
        .into_iter()
        .find(|span| span.name == name && span.as_decl().is_some())
        .unwrap()
        .signature_hash_for_scheme(ael_ast::PinScheme::Contract)
        .unwrap()
        .to_owned()
}

#[rstest]
#[case("a.rs", ("trait Api { const N:usize=choose!(x); }", "trait Api { const N:usize=choose!(x,); }"), false)]
#[case("a.rs", ("trait Api { const N:usize=choose!((x)); }", "trait Api { const N:usize=choose!((x,)); }"), false)]
#[case("a.rs", ("trait Api { const N:usize={const fn f()->usize{1} f()}; }", "trait Api { const N:usize={const fn f()->usize{2} f()}; }"), false)]
#[case("a.rs", ("trait Api<T>{fn f(x:(T,T)){a()}}", "trait Api<T,>{fn f(x:(T,T,),){b()}}"), true)]
#[case("a.ts", ("interface Api {x:string}", "export interface Api {x:string}"), false)]
#[case("a.ts", ("type Api={x:string}", "export type Api={x:string}"), false)]
#[case("a.ts", ("export interface Api {}", "export default interface Api {}"), false)]
fn api_surface(#[case] file: &str, #[case] pair: (&str, &str), #[case] same: bool) {
    assert_eq!(
        digest(file, pair.0, "Api") == digest(file, pair.1, "Api"),
        same
    );
}

#[test]
fn java_unnamed_package_has_no_module_anchor() {
    let spans = ael_langs::builtins().extract_symbols(Path::new("A.java"), "class A {}");
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].canonical_name(), "A");
    assert!(spans[0].canonical_name_eq("A"));
    assert!(!spans[0].canonical_name_eq("::A"));
}

#[rstest]
#[case("pyproject.toml", "[project]\nname='root'", "[project]\nname='member'")]
#[case("foundry.toml", "[profile.default]", "[profile.default]")]
fn workspace_units(#[case] file: &str, #[case] root: &str, #[case] member: &str) {
    let mut index = index_with![file => root];
    for dir in ["member", "other"] {
        index.insert(&format!("{dir}/{file}"), member);
    }
    index.insert("member/lib.rs", "pub struct Token;");
    let mut roots = index
        .build_units()
        .into_iter()
        .map(|u| u.root.to_string())
        .collect::<Vec<_>>();
    roots.sort();
    assert_eq!(roots, ["", "member"]);
}
