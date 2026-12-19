use std::path::Path;

use rstest::rstest;

const CUDA_MEMBERS: &str = "namespace n {
static __device__ void local();
class C { __device__ void hidden(); public: static __device__ void exposed();
protected: __device__ void derived(); };
struct S { __device__ void visible(); private: __device__ void secret(); };
}";
const LUAU_LOCALS: &str = "local function outer() local function helper() end end\nlocal f = function() local function helper() end end";
const GD_LOCALS: &str =
    "func outer():\n    const helper = 1\n    var f = func():\n        const helper = 2\n";
const CS_ACCESS: &str =
    "internal class C {public void M(){} private void P(){}} class D {public class E{}}";
const CUDA_PUBLIC: &str = "n::C::exposed n::S::visible";
const CUDA_HIDDEN: &str = "n::local n::C::hidden n::C::derived n::S::secret";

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

#[rstest]
#[case("app.luau", ("local x,y=1,2", "local x,y=1,3"))]
#[case("app.cs", ("class C {static int x=1,y=2;}", "class C {static int x=1,y=3;}"))]
#[case("app.cu", ("__device__ void x(),y(int);", "__device__ void x(),y(float);"))]
fn siblings(#[case] file: &str, #[case] pair: (&str, &str)) {
    assert_eq!(digest(file, pair.0, "x"), digest(file, pair.1, "x"));
    assert_ne!(digest(file, pair.0, "y"), digest(file, pair.1, "y"));
}

#[rstest]
#[case("app.luau", LUAU_LOCALS)]
#[case("app.gd", GD_LOCALS)]
fn function_locals_are_not_file_anchors(#[case] file: &str, #[case] source: &str) {
    let spans = ael_langs::builtins().extract_symbols(Path::new(file), source);
    assert!(spans.iter().any(|s| s.name == "outer"));
    assert!(!spans.iter().any(|s| s.name == "helper"));
}

#[rstest]
#[case("app.cu", CUDA_MEMBERS, CUDA_PUBLIC, CUDA_HIDDEN)]
#[case("app.cs", CS_ACCESS, "", "C C::M D D::E C::P")]
fn member_access(
    #[case] file: &str,
    #[case] src: &str,
    #[case] public: &str,
    #[case] hidden: &str,
) {
    let spans = ael_langs::builtins().extract_symbols(Path::new(file), src);
    for (names, visible) in [(public, true), (hidden, false)] {
        for name in names.split_whitespace() {
            let s = spans.iter().find(|s| s.qualified == name).unwrap();
            assert_eq!(s.is_public(), visible, "{name}");
            if file.ends_with(".cs") {
                assert_eq!(s.is_restricted(), name != "C::P");
            }
        }
    }
}

#[test]
fn java_unnamed_package_has_no_module_anchor() {
    let spans = ael_langs::builtins().extract_symbols(Path::new("A.java"), "class A {}");
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].canonical_name(), "A");
    assert!(spans[0].canonical_name_eq("A"));
    assert!(!spans[0].canonical_name_eq("::A"));
}

#[test]
fn single_luau_binding_retains_its_header() {
    let source = "local count:number=1";
    let spans = ael_langs::builtins().extract_symbols(Path::new("app.luau"), source);
    let count = spans.iter().find(|s| s.name == "count").unwrap();
    assert_eq!(count.signature(), Some(source));
    let expected = blake3::hash(source.as_bytes()).to_hex();
    for scheme in [ael_ast::PinScheme::Legacy, ael_ast::PinScheme::Contract] {
        assert_eq!(
            count.signature_hash_for_scheme(scheme).as_deref(),
            Some(expected.as_str())
        );
    }
}

#[rstest]
#[case(
    "Cargo.toml",
    "[workspace]\nmembers=['member']",
    "[package]\nname='member'"
)]
#[case("package.json", r#"{"workspaces":["member"]}"#, r#"{"name":"member"}"#)]
#[case("go.mod", "module root", "module member")]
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
