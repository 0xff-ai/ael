use std::sync::LazyLock;

use ael_ast::test_support::contract_hash;
use ael_ast::{FileUpdate, FileUpdateMode, Registry, Role, SymbolKind::*};

static REGISTRY: LazyLock<Registry> =
    LazyLock::new(|| Registry::from_pack(ael_lang_blood::register));

#[test]
fn namespace_sections_and_member_owners() {
    let code = r#"
        namespace shop.cart
        service Reader { fn get() -> i32 }
        service Cache { fn get() -> i32 }
        layer Live: Reader { fn get() -> i32 { 1 } }
        bundle Store = { Reader, Cache }
        pub layer Host = { Live }
        trait Key { fn value() -> i32 }
        struct Line { count: i32 }
        impl Key for Line { fn value() -> i32 { 1 } }
        fn Line.total(line: Line) -> i32 { line.count }
        struct shop.orders.cart {}
        priv fn r#type() {}
        enum State { Empty, Full }
        type Count = i32 where self > 0
        const MAX: i32 = 10
        namespace shop.orders
        fn place() {}
        fn cart.new() {}
        fn api.submit() {}
    "#;
    let i = REGISTRY.test_index(&[("src/cart.🩸", code)]);
    for (kind, names) in [
        (Interface, "Reader Cache"),
        (Class, "Live"),
        (Trait, "Key"),
        (Struct, "Line"),
        (Enum, "State"),
        (TypeAlias, "Count Store Host"),
        (Const, "MAX"),
        (
            Method,
            "Reader.get Cache.get Live.get Line.total Key_for_Line.value Key.value",
        ),
    ] {
        for name in names.split_whitespace() {
            let anchor = format!("shop.cart.{name}");
            let hits = i.resolve(&anchor).collect::<Vec<_>>();
            assert_eq!(hits.len(), 1, "{anchor}");
            assert_eq!(hits[0].kind(), kind);
            assert!(hits[0].is_public());
        }
    }
    assert!(!i.resolve("shop.cart.type").next().unwrap().is_public());
    assert_eq!(i.resolve("shop::orders::place").count(), 1);
    assert_eq!(i.resolve("shop.orders.cart.new").count(), 1);
    assert_eq!(i.resolve("api.submit").count(), 1);
    assert_eq!(i.resolve("shop.cart.place").count(), 0);
}

#[test]
fn forward_owners_and_generic_impls_have_distinct_anchors() {
    let i = REGISTRY.test_index(&[(
        "model.blood",
        r#"
        namespace app.foo
        pub struct bar.Box {}
        namespace app
        struct foo.bar {}
        struct foo {}
        trait Show<T> { fn show(x: Self) -> u64; }
        struct Foo {}
        struct Bar {}
        impl Show<u64> for Foo { fn show(x: Foo) -> u64 { 1 } }
        impl Show<str> for Foo { fn show(x: Foo) -> u64 { 2 } }
        impl Show<view str> for Bar { fn show(x: Bar) -> u64 { 3 } }
        impl lib.Call<fn(u64) -> str> for Foo { fn call(x: Foo) {} }
        impl Hash for () { fn hash(v: Self) -> u64 { 0 } }
        impl Hash for [u8; 0x0Cu32] { fn hash(v: Self) -> u64 { 1 } }
        impl<T> Hash for buf // element type
            <T> { fn hash(v: Self) -> u64 { 2 } }
        impl<T> Codec for Vec<(r#T)> { fn encode() {} }
        impl<r#T> View for r#std.Vec<T> { fn show() {} }
        impl<A, B> Solver<(A
            B)> for Coupled<A, B> { fn name() {} }
        namespace z
        struct z.z.box {}
        struct z.z.z {}
    "#,
    )]);
    for anchor in [
        "app.foo.bar.Box",
        "app.Show_u64_for_Foo.show",
        "app.Show_str_for_Foo.show",
        "app.Show_for_Bar.show",
        "app.lib_Call_for_Foo.call",
        "app.Hash_for_unit.hash",
        "app.Hash_for_array_12_u8.hash",
        "app.Hash_for_buf_T.hash",
        "app.Codec_for_Vec.encode",
        "app.View_for_Vec.show",
        "app.Solver_tuple2_A_B_for_Coupled.name",
        "z.z.z.box",
    ] {
        assert_eq!(i.resolve(anchor).count(), 1, "{anchor}");
    }
}

#[test]
fn code_contracts_and_test_bodies_are_pinned_independently() {
    let file = "core.blood";
    let code = r#"
        namespace core
        service Clock { fn now() -> i32 }
        layer Local: Clock { fn now() -> i32 { 1 } }
        impl<T: Codec> Codec for Vec<T> { fn encode() { 1 } }
        fn read() -> i32 needs { Clock } {
            // @ael-label read-clock
            Clock.now()
        }
        test "Read clock: 1!" { assert read() == 1 }
        prop "Count grows"(n: i32) where n < 10 { assert n + 1 > n }
        test "Parse args" { parse_args() }
        fn parse_args() {}
    "#;
    let mut i = REGISTRY.test_index(&[(file, code)]);
    assert_eq!(i.file_labels(file)[0].tag, "read-clock");
    assert_eq!(i.file_test_entries(file).len(), 3);
    assert_eq!(i.resolve("core.parse_args").count(), 1);
    let collision = i.resolve_verification_target_in(Some(file), "core.test.parse_args");
    assert_eq!(collision.len(), 1);
    assert!(collision[0].is_test_entry());
    let test = "core::read_clock_1";
    let entries = i.resolve_verification_target_in(Some(file), test);
    assert!(entries[0].is_test_entry() && entries[0].is_verifier_eligible());
    let body = entries[0].body_hash().unwrap().to_owned();
    let layer = contract_hash(i.file(file), "Local");
    let read = contract_hash(i.file(file), "read");
    let encode = contract_hash(i.file(file), "encode");
    i.replace_file(
        file,
        &code.replace("{ 1 }", "{ 2 }").replace("Clock.now()", "0"),
    );
    assert_eq!(layer, contract_hash(i.file(file), "Local"));
    assert_eq!(read, contract_hash(i.file(file), "read"));
    assert_eq!(encode, contract_hash(i.file(file), "encode"));
    assert_eq!(
        i.resolve(test).next().unwrap().body_hash(),
        Some(body.as_str())
    );
    i.replace_file(
        file,
        &code
            .replace("i32", "i64")
            .replace("== 1", "== 2")
            .replace("T: Codec", "T: Codec + std.Eq"),
    );
    assert_ne!(encode, contract_hash(i.file(file), "encode"));
    assert_ne!(layer, contract_hash(i.file(file), "Local"));
    assert_ne!(read, contract_hash(i.file(file), "read"));
    assert_ne!(
        i.resolve(test).next().unwrap().body_hash(),
        Some(body.as_str())
    );
}

#[test]
fn contracts_distinguish_default_operations_but_not_their_implementations() {
    let file = "clock.blood";
    for kind in ["service", "trait"] {
        let index = |body| {
            REGISTRY.test_index(&[(file, &format!("{kind} Clock {{ fn now() -> u64 {body} }}"))])
        };
        let required = index("");
        let default = index("{ 0 }");
        let changed = index("{ 1 }");
        for name in ["Clock", "now"] {
            let hash = contract_hash(default.file(file), name);
            assert_ne!(hash, contract_hash(required.file(file), name));
            assert_eq!(hash, contract_hash(changed.file(file), name));
        }
    }
}

#[test]
fn expression_separators_affect_test_and_label_pins() {
    let file = "values.blood";
    let code = r#"
        fn count() -> u64 { // @ael-label size
            let values: Vec<i32> = [4 - 1]
            values.len()
        }
        test "size" { let values: Vec<i32> = [4 - 1]; assert values.len() == 1; return }
    "#;
    let original = REGISTRY.test_index(&[(file, code)]);
    for (expr, changed) in [("4\n- 1", false), ("4\n-1", true), ("4 // split\n-1", true)] {
        let next = REGISTRY.test_index(&[(
            file,
            &code.replace("4 - 1", expr).replace("return }", "return\n}"),
        )]);
        assert_eq!(
            original.file_labels(file)[0].scope_hash != next.file_labels(file)[0].scope_hash,
            changed
        );
        assert_eq!(
            original.file_test_entries(file)[0].body_hash()
                != next.file_test_entries(file)[0].body_hash(),
            changed
        );
    }
}

#[test]
fn verifier_hashes_follow_blood_line_boundaries() {
    let file = "lines.blood";
    for (before, after, changed) in [
        ("pick(s.B)", "pick(s\n.B)", true),
        ("pick(s.B)", "pick(s\n. // flag\nB)", true),
        ("[4\n-1]", "[4\n-// subtraction\n1]", true),
        ("pick(p.0.B)", "pick(p.0\n.B)", true),
        ("pick({ s }.B)", "pick({ s }\n.B)", true),
        ("pick({ s }.b)", "pick({ s }\n.b)", false),
        ("let _ = f()", "let _ = f\n()", true),
        ("[true is(true)]", "[true\nis(true)]", true),
        ("[true is (true)]", "[true\nis (true)]", false),
        ("fail .NotFound", "fail.NotFound", true),
        ("try .NotFound", "try.NotFound", true),
        ("assert .Ok", "assert.Ok", true),
        ("fail .NotFound", "fail  .NotFound", false),
        ("fail Fault.NotFound", "fail\nFault.NotFound", true),
        ("try load()", "try\nload()", true),
        ("fail + 1", "fail\n+ 1", false),
        ("defer bump(mut n)", "defer\nbump(mut n)", true),
        ("errdefer bump(mut n)", "errdefer\nbump(mut n)", true),
        ("pick(\n.B)", "pick(.B)", false),
        ("[f |x| x]", "[f\n|x| x]", true),
        ("1 |0xff", "1\n|0xff", false),
        ("a |b |c", "a\n|b\n|c", false),
        ("// note\r assert true", "// note\r assert false", true),
        (
            "std.os.filter { s, mut o => o.push_bytes(s) }?",
            "std.os.filter\t{ s, mut o => o.push_bytes(s) }?",
            false,
        ),
    ] {
        let hash = |body: &str| {
            let code = format!("test \"example\" {{\n {body}\n}}");
            let i = REGISTRY.test_index(&[(file, &code)]);
            assert_eq!(i.parse_recovery_summaries().count(), 0);
            i.file_test_entries(file)[0].body_hash().unwrap().to_owned()
        };
        assert_eq!(hash(before) != hash(after), changed, "{after}");
    }
}

#[test]
fn foreign_bindings_and_literal_whitespace_affect_pins() {
    let file = "host.blood";
    let code = r##"
        @target(os: "linux") extern service Host { fn finish(handle: u64) -> u64 = "av_finish" }
        fn std.f32.sqrt(x: f32) -> f32 = @intrinsic("f32_sqrt")
        const SOURCE: str = "a b
second  line"
        const NOTE: str = """
            a b \""" after
            """
        const FIRST: str = r#"a\"""#
        test "kept" { assert true }
        const SECOND: str = r#"b"#
        const PARTS: str = "a b ${x + 4}"
        fn size(s: str = "a b") -> u64 { s.len() }
        test "raw" { assert r#"a b"# == SOURCE }
        test "block" {
            let s = """
                a b
                """
            assert s == SOURCE
        }
        test "bytes" { let s = b"a b" }
        test "c" { let s = c"a b" }
        test "svg" { let s = "a b ${x + 4}" }
    "##;
    let before = REGISTRY.test_index(&[(file, code)]);
    assert_eq!(before.parse_recovery_summaries().count(), 0);
    assert_eq!(before.resolve("kept").count(), 1);
    assert_eq!(before.resolve("SECOND").count(), 1);
    assert!(
        before
            .resolve("NOTE")
            .next()
            .unwrap()
            .signature()
            .unwrap()
            .contains(r#"a b \""" after"#)
    );
    assert_eq!(
        before.resolve("SOURCE").next().unwrap().signature(),
        Some("const SOURCE: str = \"a b\nsecond  line\"")
    );
    let other_os = REGISTRY.test_index(&[(file, &code.replace("linux", "macos"))]);
    assert_ne!(
        contract_hash(before.file(file), "finish"),
        contract_hash(other_os.file(file), "finish")
    );
    for name in ["Host.finish", "std.f32.sqrt"] {
        let op = before.resolve(name).next().unwrap();
        assert!(op.as_decl().unwrap().body.is_none());
    }
    let after = REGISTRY.test_index(&[(
        file,
        &code
            .replace("av_finish", "av_abort")
            .replace("f32_sqrt", "f32_abs")
            .replace("a b", "a  b"),
    )]);
    for name in ["Host", "finish", "sqrt", "SOURCE", "NOTE", "size"] {
        assert_ne!(
            contract_hash(before.file(file), name),
            contract_hash(after.file(file), name),
            "{name}"
        );
    }
    for name in ["raw", "block", "bytes", "c", "svg"] {
        assert_ne!(
            before.resolve(name).next().unwrap().body_hash(),
            after.resolve(name).next().unwrap().body_hash(),
            "{name}"
        );
    }
    let compact = REGISTRY.test_index(&[(
        file,
        &code.replace("x + 4", "x+4").replace("s: str", "s:str"),
    )]);
    let header = |span: &ael_ast::SymbolSpan| {
        span.signature_hash_for_scheme(ael_ast::PinScheme::Legacy)
            .unwrap()
    };
    for name in ["size", "PARTS"] {
        let original = header(before.resolve(name).next().unwrap());
        assert_eq!(original, header(compact.resolve(name).next().unwrap()));
        assert_ne!(original, header(after.resolve(name).next().unwrap()));
    }
    assert_eq!(
        before.resolve("svg").next().unwrap().body_hash(),
        compact.resolve("svg").next().unwrap().body_hash()
    );
}

#[test]
fn literal_titles_and_colliding_slugs_produce_independent_verifiers() {
    let i = REGISTRY.test_index(&[
        ("env.blood", "namespace app; const HOME: str = \"app\""),
        (
            "checks.blood",
            r##"
            namespace app
            fn parse_args() {}
            test "parse args" { assert true }
            test "parse-args" { assert false }
            test "🩸" { assert true }
            test "handles $HOME and ${HOME}\npaths" { assert HOME != "" }
            test // regression coverage
                r#"name "quoted" $HOME \escapes"# { assert true }
            test """
                handles $HOME
                and ${USER}
                """ { assert true }
            test "keeps ${} and $if" { assert true }
        "##,
        ),
    ]);
    let file = "checks.blood";
    assert!(i.parse_recovery_summaries().next().is_none());
    assert_eq!(i.file_test_entries(file).len(), 7);
    for name in [
        "app.test.parse_args",
        "app.test.parse_args_2",
        "app.test",
        "app.handles_home_and_home_paths",
        "app.name_quoted_home_escapes",
        "app.handles_home_and_user",
        "app.keeps_and_if",
    ] {
        let hits = i.resolve_verification_target_in(Some(file), name);
        assert_eq!(hits.len(), 1, "{name}");
        assert!(hits[0].is_test_entry());
    }
}

#[test]
fn block_titles_preserve_escaped_delimiters_and_carriage_return_lines() {
    let file = "checks.blood";
    let i = REGISTRY.test_index(&[
        (
            file,
            "test \"\"\"\r  before \\\"\"\" after\r  \"\"\" { assert true }",
        ),
        (
            "package.blood",
            "Package { name: \"app\" unloaded: [\"\"\"\r  old.blood\r  \"\"\"] }",
        ),
        ("old.blood", "fn old() {}"),
    ]);
    assert_eq!(i.role("old.blood"), Some(Role::Irrelevant));
    assert_eq!(
        i.resolve_verification_target_in(Some(file), "before_after")
            .len(),
        1
    );
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn inherited_std_namespace_follows_paths_and_batch_edits_until_an_explicit_namespace() {
    let mut i = REGISTRY.test_index(&[
        (
            "std/a.blood",
            "fn f() {} namespace ws; struct Diagnostic {}",
        ),
        ("b.blood", "fn g() { f() } fn item.new() {} struct item {}"),
        (
            "caller.blood",
            "namespace app; fn run() { std.f(); std.g() }",
        ),
    ]);
    assert_eq!(i.resolve("std.f").count(), 1);
    assert_eq!(i.resolve("ws.Diagnostic").count(), 1);
    assert_eq!(i.resolve("std.g").count(), 0);
    let package = r#"Package { name: "app" batches: [
        Batch { name: "std", include: ["b.blood"] }
        Batch { name: "app", include: ["*.blood"] }
    ] }"#;
    i.replace_file("package.blood", package);
    assert_eq!(i.resolve("std.g").count(), 1);
    assert_eq!(i.resolve("std.item.new").count(), 1);
    i.replace_file("package.blood", &package.replace("std", "lib"));
    assert_eq!(i.resolve("std.g").count(), 0);
    assert_eq!(i.resolve("std.item.new").count(), 0);
    assert_eq!(i.resolve("std.f").count(), 1);
    i.replace_file("package.blood", r#"Package { name: "std" }"#);
    assert_eq!(i.resolve("std.g").count(), 1);
}

#[test]
fn last_replacement_decides_if_a_workspace_file_is_a_module() {
    let path = "tools/workspace.blood";
    let edit = |src: &str| FileUpdate {
        path: path.into(),
        mode: FileUpdateMode::Replace,
        bytes: src.into(),
    };
    let module = "fn helper() {}";
    let manifest = r#"Workspace { members: ["app"] }"#;
    let mut i = REGISTRY.test_index(&[("tools/main.blood", "fn run() {}")]);
    i.apply_batch(&[edit(module), edit(manifest)]);
    assert_eq!(i.role(path), None);
    assert_eq!(i.role("tools/main.blood"), Some(Role::Irrelevant));
    i.apply_batch(&[edit(manifest), edit(module)]);
    assert_eq!(i.resolve("helper").count(), 1);
    assert_eq!(i.role("tools/main.blood"), Some(Role::Production));
}

#[test]
fn workspace_batches_override_inferred_test_roles_on_manifest_edits() {
    let file = "src/host/tests/render.blood";
    let mut i = REGISTRY.test_index(&[
        ("workspace.blood", r#"Workspace { members: ["src"] }"#),
        (
            "src/package.blood",
            r#"Package { name: "studio" batches: [
            Batch { name: "host" include: ["src/host/*.blood"] }
            Batch { name: "suite" marks: ([(Test)]) include: ["src/suite.blood"] }
            Batch { name: "verify" marks: [. Test] include: ["src"] exclude: ["src/workspace.blood", "src/v[1].blood"] }
        ] }"#,
        ),
        (file, "fn draw() {}"),
        ("skills/example.blood", "fn draw() {}"),
        ("src/suite.blood", "fn setup() {}"),
        ("src/check.blood", r#"test "draw" { draw() }"#),
        ("src/v[1].blood", "fn old() {}"),
        ("src/v1.blood", "fn current() {}"),
        ("src/workspace.blood", "fn switch() {}"),
        ("tools/package.blood", r#"Package { name: "tools" }"#),
        ("tools/workspace.blood", r#"Workspace { members: ["."] }"#),
        ("tools/tests.blood", r#"test "tool" { assert true }"#),
    ]);
    assert_eq!(i.build_units().len(), 2);
    assert_eq!(i.role("src/workspace.blood"), Some(Role::Irrelevant));
    assert_eq!(i.role("src/v[1].blood"), Some(Role::Irrelevant));
    assert_eq!(i.role("src/v1.blood"), Some(Role::Test));
    assert_eq!(i.role("tools/workspace.blood"), None);
    assert_eq!(i.role("skills/example.blood"), Some(Role::Irrelevant));
    assert_eq!(i.resolve("draw").count(), 1);
    assert_eq!(i.role(file), Some(Role::Production));
    assert_eq!(i.role("src/suite.blood"), Some(Role::Test));
    assert_eq!(i.role("src/check.blood"), Some(Role::Test));
    i.replace_file("src/package.blood", r#"Package { name: "studio" }"#);
    assert_eq!(i.role("src/workspace.blood"), Some(Role::Production));
    assert_eq!(i.role(file), Some(Role::Test));
    assert_eq!(i.role("src/check.blood"), Some(Role::Production));
}

#[test]
fn standalone_selectors_strip_checkout_prefixes_once_and_omit_unloaded_parse_errors() {
    let manifest = r#"Package { name: "http"
        batches: [Batch { include: ["pkg/http/*.blood"] exclude: ["http/disabled.blood", "./http/inner.blood"] }]
        unloaded: ["pkg/http/old.blood"]
    }"#;
    let config = REGISTRY.config_from_exclude_patterns(&[]).with_languages(
        REGISTRY
            .select_languages([ael_lang_blood::ID].into())
            .unwrap(),
    );
    let mut root =
        ael_ast::SymbolIndex::for_checkout(std::path::Path::new("pkg/http"), &config, &REGISTRY);
    root.insert("package.blood", manifest);
    assert_eq!(root.classify_path("http.blood"), Role::Production);
    assert_eq!(root.classify_path("disabled.blood"), Role::Irrelevant);
    assert_eq!(root.classify_path("old.blood"), Role::Irrelevant);
    let mut i = REGISTRY.test_index(&[
        ("pkg/http/package.blood", manifest),
        ("pkg/http/http.blood", "fn fetch() {}"),
        ("pkg/http/disabled.blood", "fn fetch() {}"),
        ("pkg/http/http/inner.blood", "fn fetch() {}"),
        ("pkg/http/old.blood", "fn incomplete("),
    ]);
    assert_eq!(i.resolve("fetch").count(), 1);
    assert_eq!(i.role("pkg/http/http.blood"), Some(Role::Production));
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    i.replace_file(
        "pkg/http/package.blood",
        &manifest.replace("old.blood", "other.blood"),
    );
    assert_eq!(i.parse_recovery_summaries().count(), 1);
}
