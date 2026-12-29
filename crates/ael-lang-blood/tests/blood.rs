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
fn layer_and_impl_operations_do_not_take_the_anchor_of_an_ordinary_item() {
    let file = "app.blood";
    let i = REGISTRY.test_index(&[(
        file,
        "namespace q
        pub service Source { fn read() -> u64 }
        pub layer api: Source { fn read() -> u64 { 9 } }
        namespace q.api
        pub fn read() -> u64 { 7 }
        namespace q
        pub trait Show { fn read(x: Self) -> u64 }
        pub struct Cell {}
        impl Show for Cell { fn read(x: Cell) -> u64 { 9 } }
        namespace q.Show_for_Cell
        pub fn read() -> u64 { 7 }
        namespace q
        pub fn run() -> u64 { api.read() }",
    )]);
    for (anchor, kind) in [
        ("q.api.read", Function),
        ("q.api.layer.read", Method),
        ("q.Show_for_Cell.read", Function),
        ("q.Show_for_Cell.impl.read", Method),
    ] {
        let hits = i.resolve(anchor).collect::<Vec<_>>();
        assert_eq!(hits.len(), 1, "{anchor}");
        assert_eq!(hits[0].kind(), kind);
    }
    assert_eq!(
        i.import_names(file).last().unwrap()[file]
            .as_deref()
            .unwrap(),
        ["q::api::read"]
    );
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
        impl<T> Hash for lib.buf<T> { fn hash(v: Self) -> u64 { 3 } }
        impl Hash for lib.buf_T { fn hash(v: Self) -> u64 { 4 } }
        impl<T> Hash for r#buf<T> { fn hash(v: Self) -> u64 { 5 } }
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
        "app.Hash_for_lib_buf.hash",
        "app.Hash_for_lib_buf_T.hash",
        "app.Hash_for_buf.hash",
        "app.Codec_for_Vec.encode",
        "app.View_for_Vec.show",
        "app.Solver_tuple2_A_B_for_Coupled.name",
        "z.z.z.box",
    ] {
        assert_eq!(i.resolve(anchor).count(), 1, "{anchor}");
    }
}

#[test]
fn generic_defaults_reference_types_without_creating_new_parameters() {
    let code = r#"
        namespace app
        struct Cell<T = Id> { value: T }
        enum Choice<T = u64> { Just(T), None }
        trait Echo<T: Key = Id> { fn echo(x: T) -> T }
        struct Pair<T = app.Cell<Id>, U = Id> { left: T, right: U }
        struct Data<T = [u8; 4]> { value: T }
        struct Ordered<T = Id, Id = u64, Other = Id> { first: T, next: Id, last: Other }
        fn keep<Key: Key>(move x: Key) -> Key { x }
    "#;
    let i = REGISTRY.test_index(&[
        (
            "types.blood",
            "namespace app; struct Id {} trait Key {} impl Key for Id {}",
        ),
        ("cell.blood", code),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let names: Vec<_> = i
        .file_imports("cell.blood")
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(
        names,
        ["Id", "Key", "Id", "app.Cell", "Id", "Id", "Id", "Key"]
    );
    assert_eq!(i.imports("cell.blood")[0], ["types.blood"]);
}

#[test]
fn specialized_functions_as_values_keep_type_uses_and_source_offsets() {
    let file = "main.blood";
    let line = "    use_it(gw<Vec<api.Value>>, gw<u64>); next()";
    let source = format!("fn run() {{\n{line}\n}}");
    let i = REGISTRY.test_index(&[
        (file, &source),
        ("api.blood", "namespace api; struct Value {}"),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let uses: Vec<_> = i.file_imports(file).collect();
    let names: Vec<_> = uses
        .iter()
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(names, ["use_it", "gw", "Vec", "api.Value", "gw", "next"]);
    assert_eq!(i.resolve_import_targets(uses[3]), ["api.blood"]);
    assert_eq!(uses[5].bytes.start, source.find("next").unwrap());
}

#[test]
fn a_generic_call_with_only_a_trailing_closure_keeps_type_and_value_scopes() {
    for body in [
        "measure<Metric> { n => n + Metric }",
        "measure<Metric> { n => n + Metric } + 1",
        "measure<Vec<Metric>> { n => n + Metric }",
        "measure<Metric, bool> { n => n + Metric }",
        "let x = measure<Metric, bool> { n => n + Metric }; x",
    ] {
        let source = format!("fn run(Metric: u64) -> u64 {{ {body} }}");
        let i = REGISTRY.test_index(&[
            ("model.blood", "pub struct Metric { n: u64 }"),
            ("main.blood", &source),
        ]);
        assert_eq!(i.parse_recovery_summaries().count(), 0, "{body}");
        let sites: Vec<_> = i
            .file_imports("main.blood")
            .filter(|s| i.resolve_import_targets(s) == ["model.blood"])
            .map(|s| s.bytes.start)
            .collect();
        assert_eq!(
            sites,
            [source.match_indices("Metric").nth(1).unwrap().0],
            "{body}"
        );
    }
}

#[test]
fn specialization_before_a_newline_uses_type_scope_not_value_scope() {
    let file = "run.blood";
    let i = REGISTRY.test_index(&[
        ("model.blood", "struct Metric {}"),
        (
            file,
            "fn read(Metric: u64) {
            use_it(gw<Metric>
                Metric)
            use_it(gw<Vec<Metric>>
                Metric)
            use_it(gw<Metric, Metric>
                Metric)
            let ok = 0 < Metric && Metric >
                0
        }
        fn compare(v: u64, Metric: u64) -> bool {
            v
              < Metric > (false)
        }
        fn compare_result(Metric: u64) -> bool {
            value() < Metric > (false)
        }
        fn call(Metric: u64) {
            value().accept<Metric>()
        }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let lines: Vec<_> = i
        .file_imports(file)
        .filter(|s| s.import_ref().unwrap().specifier == "Metric")
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(lines, [2, 4, 6, 6, 19]);
}

#[test]
fn view_on_its_own_line_is_a_tuple_field_not_a_borrow() {
    let file = "signature.blood";
    let mut i = REGISTRY.test_index(&[
        ("model.blood", "pub struct view {}"),
        (file, "fn take(x: (view str)) {}"),
    ]);
    let borrowed = contract_hash(i.file(file), "take");
    assert!(i.imports(file).is_empty());
    i.replace_file(file, "fn take(x: (view\n str)) {}");
    assert_ne!(borrowed, contract_hash(i.file(file), "take"));
    assert_eq!(i.imports(file), [vec!["model.blood"]]);
    assert!(
        i.resolve("take")
            .next()
            .unwrap()
            .signature()
            .unwrap()
            .contains("(view, str)")
    );
}

#[test]
fn view_is_a_name_in_call_arguments() {
    let i = REGISTRY.test_index(&[
        ("values.blood", "pub const view: u64 = 7"),
        (
            "use.blood",
            "fn add(a: u64, b: u64) -> u64 { a + b }
             fn read() -> u64 { add(view\n 3) + add(view - 1, view) }",
        ),
    ]);
    let sites: Vec<_> = i
        .file_imports("use.blood")
        .filter(|s| s.name == "view")
        .map(|s| i.resolve_import_targets(s))
        .collect();
    assert_eq!(sites, vec![vec!["values.blood"]; 3]);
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
    for (before, expr, changed) in [
        ("4 - 1", "4\n- 1", false),
        ("4 - 1", "4\n-1", true),
        ("4 - 1", "4 // split\n-1", true),
        ("pick(run { => 1 })", "pick(run\n { => 1 })", true),
    ] {
        let original = REGISTRY.test_index(&[(file, &code.replace("4 - 1", before))]);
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
        ("xs[..=limit]", "xs[..limit]", true),
        ("xs[..=1]", "xs[ ..= 1 ]", false),
        (
            "match p { Point { n } => n }",
            "match p { Point\n { n } => n }",
            false,
        ),
        (
            "pick((Packet\n) { value })",
            "pick(Packet\n { value })",
            true,
        ),
        (
            "pick((Packet\n) { value })",
            "pick(Packet { value })",
            false,
        ),
        (
            "pick((Packet) { value })",
            "pick((Packet)\n { value })",
            true,
        ),
        ("pick(tag\"hi\")", "pick(tag\n\"hi\")", true),
        (r#"pick(tag"""hi""")"#, "pick(tag\n\"\"\"hi\"\"\")", true),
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
        ("calc(1 |MASK, add: 2)", "calc(1\n|MASK, add: 2)", false),
        ("a |b |c", "a\n|b\n|c", false),
        ("n is 1 |LIMIT|3", "n is 1\n|LIMIT|3", false),
        (
            "loop { if flag ?? break m is .None {} { assert false } }",
            "loop { if flag ?? break m is .None {}\n{ assert false } }",
            true,
        ),
        (
            "if m is .Some { value }\n{ assert false }",
            "if m is .Some\n{ value }\n{ assert false }",
            true,
        ),
        (
            "if m is .Some { value } { step() }",
            "if m is .Some\n{ value } { step() }",
            false,
        ),
        (
            "if m is .Some { value: x }\n{ step() }",
            "if m is .Some\n{ value: x }\n{ step() }",
            false,
        ),
        ("// note\r assert true", "// note\r assert false", true),
        (
            "std.os.filter { s, mut o => o.push_bytes(s) }?",
            "std.os.filter\t{ s, mut o => o.push_bytes(s) }?",
            false,
        ),
        (
            "std.os.filter { s, mut o => o.push_bytes(s) }?;",
            "std.os.filter{ s, mut o => o.push_bytes(s) }?;",
            false,
        ),
        ("use_it(gw<u64>)", "use_it(gw<u64>())", true),
        ("v<Metric>(false)", "v\n<Metric>(false)", true),
        (
            "value() < Metric > (false)",
            "value()\n< Metric > (false)",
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
    let i = REGISTRY.test_index(&[
        ("function.blood", "fn is(x: bool) -> bool { !x }"),
        (
            file,
            "test \"call\" { let v = [true is(true)]; let w = [true\nis(true)] }",
        ),
    ]);
    let mut calls = i.file_inline_test_imports(file);
    assert_eq!(
        i.resolve_import_targets(calls.next().unwrap()),
        ["function.blood"]
    );
    assert!(calls.next().is_none());
}

#[test]
fn pinned_callees_use_item_scope_and_keep_the_pin_in_the_verifier() {
    let file = "calls.blood";
    let source = r#"namespace p
        pub fn pinned() -> u64 { let g = 42u64; g@#b410c2fc(1) }
        test "pinned call" { let g = 3u64; assert g@#b410c2fc(1) == 4 }
        fn dotted(a: str) { std@#01000000.test.expect(a, "want") }"#;
    let mut i = REGISTRY.test_index(&[
        (
            "values.blood",
            "namespace p; pub fn g(n: u64) -> u64 { n + 3 }",
        ),
        (file, source),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(i.imports(file)[0], ["values.blood"]);
    i.assert_external(i.file_imports(file).nth(1).unwrap(), "std.test.expect");
    assert_eq!(
        i.resolve_import_targets(i.file_inline_test_imports(file).next().unwrap()),
        ["values.blood"]
    );
    let original = i.file_test_entries(file)[0].body_hash().unwrap().to_owned();
    i.replace_file(file, &source.replace("b410c2fc", "b410c2fc88"));
    assert_ne!(i.file_test_entries(file)[0].body_hash().unwrap(), &original);
}

#[test]
fn self_references_name_the_enclosing_function_unless_shadowed() {
    let file = "rec.blood";
    let i = REGISTRY.test_index(&[(
        file,
        "namespace p
        pub fn sum(n: u64) -> u64 { if n == 0 { 0 } else { n + self(n - 1) } }
        priv fn api.count(n: u64) -> u64 { if n == 0 { 0 } else { r#self(n - 1) } }
        pub fn ordinary() -> u64 { let r#self = 7u64; self }
        pub fn escaped() -> u64 { let r#self = 8u64; r#self }
        type Positive = u64 where self > 0",
    )]);
    assert_eq!(i.imports(file), vec![vec![file]; 2]);
    let names: Vec<_> = i
        .file_named_imports(file)
        .into_iter()
        .map(|s| s.symbol)
        .collect();
    assert_eq!(names, ["p::sum", "api::count"]);
}

#[test]
fn dotted_self_uses_the_complete_path_before_recursion() {
    let i = REGISTRY.test_index(&[
        (
            "values.blood",
            "namespace p.r#self; pub const PORT: u64 = 7",
        ),
        (
            "read.blood",
            "namespace p; pub fn read() -> u64 { self.PORT }",
        ),
    ]);
    assert_eq!(i.imports("read.blood"), [vec!["values.blood"]]);
    assert_eq!(
        i.import_names("read.blood")[0]["values.blood"]
            .as_deref()
            .unwrap(),
        ["p::self::PORT"]
    );
}

#[test]
fn self_type_paths_outside_trait_dispatch_resolve_as_expressions() {
    let i = REGISTRY.test_index(&[
        (
            "values.blood",
            "namespace p.r#Self; pub fn read() -> u64 { 7 }",
        ),
        (
            "calls.blood",
            "namespace p
            pub fn run() -> u64 { Self.read() }
            pub trait Readable {
                fn read() -> u64
                fn again() -> u64 { Self.read() }
            }",
        ),
    ]);
    assert_eq!(i.imports("calls.blood"), [vec!["values.blood"]]);
    assert_eq!(
        i.file_imports("calls.blood").next().unwrap().start_line(),
        2
    );
}

#[test]
fn self_patterns_name_the_impl_target_not_a_namespace() {
    let i = REGISTRY.test_index(&[
        ("other.blood", "namespace p.r#Self; pub const Shut: u64 = 7"),
        (
            "types.blood",
            "namespace p
            pub enum Door { Open { n: i32 }, Shut }
            pub struct Tf { fd: i32, extra: i32 }
            pub trait Read { fn read(move d: Self) -> i32 }",
        ),
        (
            "read.blood",
            "namespace p
            impl Read for Door {
                fn read(move d: Self) -> i32 {
                    match move d { Self.Open { n } => n, Self.Shut => 0i32 }
                }
            }
            impl Read for Tf {
                fn read(move d: Self) -> i32 {
                    let Self { fd, .. } = move d
                    fd
                }
            }",
        ),
    ]);
    assert_eq!(i.imports("read.blood"), vec![vec!["types.blood"]; 7]);
    let names = i.import_names("read.blood");
    for use_site in &names[2..4] {
        assert_eq!(use_site["types.blood"].as_deref().unwrap(), ["p::Door"]);
    }
    assert_eq!(names[6]["types.blood"].as_deref().unwrap(), ["p::Tf"]);
}

#[test]
fn constants_and_tests_look_up_names_without_a_recursive_self_binding() {
    let file = "alias.blood";
    let i = REGISTRY.test_index(&[
        (
            "values.blood",
            "namespace p.p; pub const PORT: u64 = 7
            namespace p; pub const r#self: u64 = 7",
        ),
        (
            file,
            r#"namespace p
            pub const PORT: u64 = p.PORT
            pub const NAMED: u64 = r#self
            type Positive = u64 where r#self > 0
            test "seven" { assert self == 7; assert r#self == 7 }"#,
        ),
    ]);
    let names = i.import_names(file);
    assert_eq!(names[0]["values.blood"].as_deref().unwrap(), ["p::p::PORT"]);
    assert_eq!(names[1]["values.blood"].as_deref().unwrap(), ["p::self"]);
    assert_eq!(names.len(), 2);
    let tests: Vec<_> = i
        .file_inline_test_imports(file)
        .map(|s| i.resolve_import_targets(s))
        .collect();
    assert_eq!(tests, vec![vec!["values.blood"]; 2]);
}

#[test]
fn grouped_namespace_prefixes_do_not_capture_constructor_fields() {
    let source = "namespace demo; pub fn read(model: u64) -> u64 {
        let packet = (model).Packet { value: model }
        let next = ((model).inner).Packet { value: model }
        let last = (model).Wrap<u64> { value: model }
        packet.value + next.value + last.value
    }";
    let i = REGISTRY.test_index(&[
        (
            "model.blood",
            "namespace model; pub struct Packet { value: u64 }
            pub struct Wrap<T> { value: T }
            namespace model.inner; pub struct Packet { value: u64 }",
        ),
        ("read.blood", source),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(i.imports("read.blood"), vec![vec!["model.blood"]; 3]);
    for site in i.file_imports("read.blood") {
        assert!(source[site.bytes.start..].starts_with("model)"));
    }
}

#[test]
fn constructor_heads_use_item_scope_only_on_the_same_line() {
    let file = "run.blood";
    let i = REGISTRY.test_index(&[
        ("model.blood", "pub struct Packet { value: u64 }"),
        (
            file,
            "fn run(Packet: bool, value: u64) {
            if (Packet) { pick((Packet) { value }) }
            pick((Packet)
                 { value })
            let packet = ((Packet)) { value: 1 }
            pick(Packet
                 { value })
            pick(Packet { value })
            pick((Packet
            ) { value })
        }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let sites: Vec<_> = i
        .file_imports(file)
        .filter(|site| site.name == "Packet")
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(sites, [2, 5, 8, 9]);
}

#[test]
fn adjacent_string_tags_select_the_interpolator_instead_of_a_value() {
    let file = "main.blood";
    let i = REGISTRY.test_index(&[
        (
            "tag.blood",
            "@interpolator pub fn tag.begin(n: u64, size: u64) -> Builder { Builder {} }",
        ),
        ("value.blood", "pub const tag: u64 = 0"),
        (file, "test \"tag\" { pick(tag\"hi\"); pick(tag\n\"hi\") }"),
    ]);
    let sites: Vec<_> = i
        .file_inline_test_imports(file)
        .filter(|s| s.name.starts_with("tag"))
        .map(|s| i.resolve_import_targets(s))
        .collect();
    assert_eq!(sites, [vec!["tag.blood"], vec!["value.blood"]]);
}

#[test]
fn discards_do_not_bind_an_escaped_underscore() {
    let file = "caller.blood";
    let i = REGISTRY.test_index(&[
        ("value.blood", "pub const r#_: u64 = 7"),
        (
            file,
            "fn read(_: u64) -> u64 { let _ = 4; r#_ }
                fn local(r#_: u64) -> u64 { r#_ }",
        ),
    ]);
    assert_eq!(i.imports(file), [vec!["value.blood"]]);
    assert_eq!(i.file_imports(file).next().unwrap().start_line(), 1);
}

#[test]
fn line_leading_as_and_catch_start_calls_except_in_explicit_try() {
    let i = REGISTRY.test_index(&[
        (
            "helpers.blood",
            "namespace p; pub fn as() -> u64 { 7 }
            pub fn catch(cb: u64 -> u64) -> u64 { cb(2) }",
        ),
        (
            "calls.blood",
            "namespace p
            pub fn first() -> u64 {
                let _ = 1u64
                as()
            }
            pub fn second() -> u64 {
                let _ = 1u64
                catch { x => x }
            }
            pub fn third() { try { first() }
                catch { _ => 0 } }",
        ),
    ]);
    assert_eq!(
        i.imports("calls.blood"),
        [
            vec!["helpers.blood"],
            vec!["helpers.blood"],
            vec!["calls.blood"]
        ]
    );
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn line_ending_contextual_names_do_not_consume_the_next_statement() {
    let file = "read.blood";
    let i = REGISTRY.test_index(&[
        (
            "values.blood",
            "pub const fail: u64 = 7; pub const try: u64 = 5; pub const n: u64 = 3",
        ),
        (
            file,
            "fn read() -> u64 { let n = fail\n n }
                fn read_other() -> u64 { let n = try // a name\n n }
                fn shadow(fail: u64) -> u64 { let n = fail\n n }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let names: Vec<_> = i
        .file_imports(file)
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(names, ["fail", "try"]);
}

#[test]
fn trailing_closures_belong_to_the_initializer_even_without_parentheses() {
    let file = "calls.blood";
    let mut i = REGISTRY.test_index(&[
        (
            "values.blood",
            "const n: u64 = 7; fn apply(f: u64 -> u64) -> u64 { f(1) }",
        ),
        (file, ""),
    ]);
    for call in [
        "apply { x => x + n }",
        "apply { x => x + n } + 1",
        "(apply) { x => x + n } + 1",
    ] {
        let source = format!("fn read() -> u64 {{ let n = {call}\n n }}");
        i.replace_file(file, &source);
        assert_eq!(
            i.imports(file),
            [vec!["values.blood"], vec!["values.blood"]]
        );
    }
    i.replace_file(
        file,
        "fn run() -> bool fails { Trouble } { load { => true }? }",
    );
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn field_values_accept_trailing_block_calls() {
    for callee in ["g", "(g)", "api.g"] {
        let file = "make.blood";
        let source = format!("fn make() -> Thing {{ Thing {{ f: {callee} {{ x => x }} }} }}");
        let i = REGISTRY.test_index(&[
            ("values.blood", "struct Thing { f: u64 } const x: u64 = 456"),
            (
                "calls.blood",
                "fn g(cb: u64 -> u64) -> u64 { cb(1) }
                             namespace api; fn g(cb: u64 -> u64) -> u64 { cb(1) }",
            ),
            (file, &source),
        ]);
        assert_eq!(i.parse_recovery_summaries().count(), 0, "{callee}");
        assert_eq!(
            i.imports(file),
            [
                vec!["values.blood"],
                vec!["values.blood"],
                vec!["calls.blood"]
            ],
            "{callee}"
        );
    }
}

#[test]
fn newline_blocks_see_completed_bindings_unlike_trailing_closures() {
    let i = REGISTRY.test_index(&[
        ("data.blood", "pub const port: u64 = 0"),
        (
            "calls.blood",
            "fn make() -> u64 { 1 }
            fn wrap(cb: () -> ()) -> u64 { cb(); 2 }
            fn consume(_x: u64) {}
            fn first() -> u64 {
                let port = make()
                { consume(port) }
                port
            }
            fn other() -> u64 {
                let port = wrap() { consume(port) }
                port
            }",
        ),
    ]);
    let sites: Vec<_> = i
        .file_imports("calls.blood")
        .filter(|s| s.qualified == "port")
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(sites, [10]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn typed_trailing_pipes_bind_their_body_but_leave_bitwise_or_alone() {
    let file = "calls.blood";
    let i = REGISTRY.test_index(&[
        ("values.blood", "const x: u64 = 7"),
        (
            file,
            "fn read() -> u64 {
            if check() |x: u64| { x } is 1 { 2 } else { 3 }
        }
        fn plus() { apply(7) |mut x: u64, y: u64| x + y }
        fn nested() -> u64 { combine(gw<u64>) |x: u64| x }
        fn mask() -> u64 { bits() | x }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let names: Vec<_> = i
        .file_imports(file)
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(names, ["check", "apply", "combine", "gw", "bits", "x"]);
}

#[test]
fn newline_separated_closure_arguments_bind_parameters_instead_of_reading_globals() {
    let file = "calls.blood";
    let i = REGISTRY.test_index(&[
        ("values.blood", "const x: u64 = 9; const y: u64 = 3"),
        (
            file,
            "fn read() {
            apply(7u64
                |x| x + y)
            apply2(7u64
                |mut x: u64, y: u64| x + y)
            let bits = x
                |y
                |x
            calc(1u64
                |x, add: 2)
        }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let names: Vec<_> = i
        .file_imports(file)
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(names, ["apply", "y", "apply2", "x", "y", "x", "calc", "x"]);
}

#[test]
fn line_leading_negation_sees_the_preceding_local_binding() {
    let file = "math.blood";
    let i = REGISTRY.test_index(&[
        ("values.blood", "const n: i64 = 19"),
        (
            file,
            "fn inverse(a: i64) -> i64 { let n: i64 = a / 2\n -n * n + n }
                fn offset(a: i64) -> i64 { let n = a\n - n; n }
                fn pair(a: i64) { let n: Vec<i64> = [a\n -n] }",
        ),
    ]);
    let lines: Vec<_> = i
        .file_imports(file)
        .filter(|s| s.import_ref().unwrap().specifier == "n")
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(lines, [4, 6]);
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
fn canonical_names_respect_scope_and_labels_follow_the_hashed_declaration() {
    let file = "checks.blood";
    let mut i = REGISTRY.test_index(&[(
        file,
        r#"
        test "run" { assert true }
        namespace a
        // @ael-label before-test
        test "read me" { assert true } fn run() { // @ael-label guard
            work()
        }
        namespace b.a
        test "read-me" { // @ael-label test-only
            assert false
        }
    "#,
    )]);
    for name in ["a.read_me", "b.a.read_me"] {
        assert_eq!(i.resolve_verification_target_in(Some(file), name).len(), 1);
    }
    assert_eq!(i.file_labels(file).len(), 1);
    assert_eq!(i.file_labels(file)[0].tag, "guard");
    let code = i.resolve_scoped(&Default::default(), "run");
    assert_eq!(code.len(), 1);
    assert_eq!(code[0].canonical_name(), "a::run");
    assert!(i.resolve_verification_target_in(None, "run")[0].is_test_entry());
    i.insert("other.blood", "namespace b.a; fn run() {}");
    let owned = ["other.blood".to_owned()].into();
    let matches = i.resolve_scoped(&owned, "a.run");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].canonical_name(), "b::a::run");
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
            test "keeps ${r"\xZZ"}" { assert true }
            test "keeps ${r#r"a\"b"}" { assert true }
            test """
                ${{ "}\x62" }}\x41
                """ { assert true }
            test """
                reads ${
42}
                """ { assert true }
        "##,
        ),
    ]);
    let file = "checks.blood";
    assert!(i.parse_recovery_summaries().next().is_none());
    assert_eq!(i.file_test_entries(file).len(), 11);
    for name in [
        "app.test.parse_args",
        "app.test.parse_args_2",
        "app.test",
        "app.handles_home_and_home_paths",
        "app.name_quoted_home_escapes",
        "app.handles_home_and_user",
        "app.keeps_and_if",
        "app.keeps_r_xzz",
        "app.keeps_r_r_a_b",
        "app.x62_a",
        "app.reads_42",
    ] {
        let hits = i.resolve_verification_target_in(Some(file), name);
        assert_eq!(hits.len(), 1, "{name}");
        assert!(hits[0].is_test_entry());
    }
    assert_eq!(i.file_inline_test_imports(file).count(), 1);
}

#[test]
fn test_titles_keep_nested_byte_and_block_literals_verbatim() {
    let file = "titles.blood";
    let i = REGISTRY.test_index(&[(
        file,
        r#"
        test "keeps ${b"${"}" { assert true }
        test "block ${"""
            " quoted \x41
            """} kept" { assert true }
    "#,
    )]);
    for name in ["keeps_b", "block_quoted_x41_kept"] {
        assert_eq!(
            i.resolve_verification_target_in(Some(file), name).len(),
            1,
            "{name}"
        );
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
fn test_titles_and_runner_attributes_are_data_not_expressions() {
    let file = "check.blood";
    let code = r#"
        @tag("slow") @timeout(ms: 20) test "price ${x + 4}" { assert true }
        @skip("soon") @seed(42) @trials(12) prop "valid"(n: i32) { assert n == n }
    "#;
    let mut i = REGISTRY.test_index(&[
        (
            "lib.blood",
            "fn tag() {} fn timeout() {} fn seed() {} fn skip() {} fn x() {}",
        ),
        (file, code),
    ]);
    assert_eq!(i.file_inline_test_imports(file).count(), 0);
    let title = contract_hash(i.file(file), "price_x_4");
    let prop = contract_hash(i.file(file), "valid");
    i.replace_file(file, &code.replace("x + 4", "x+4").replace("42", "43"));
    assert_ne!(title, contract_hash(i.file(file), "price_x_4"));
    assert_ne!(prop, contract_hash(i.file(file), "valid"));
}

#[test]
fn compiler_metadata_and_structural_copy_are_not_imports() {
    let i = REGISTRY.test_index(&[
        (
            "names.blood",
            "namespace p; pub fn todo() {} pub struct Copy {} pub trait Eq {}",
        ),
        (
            "model.blood",
            r#"namespace p
            @todo("b1234") pub fn run() {}
            @derive(Copy, Eq) pub struct Point { x: u64 }
            @derive(std.Copy) pub enum Stamp { Ready, Done }
            pub fn use_copy(x: Copy) {}
            namespace std
            @prelude @interior_mut priv struct Cell { value: u64 }"#,
        ),
    ]);
    let names: Vec<_> = i
        .file_imports("model.blood")
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, ["Eq", "Copy"]);
}

#[test]
fn private_service_operations_and_attribute_paths_remain_visible_to_siblings() {
    let i = REGISTRY.test_index(&[
        (
            "ops.blood",
            r#"namespace lib; priv extern service Host {
            fn read() -> u64 = "host_read"
            fn write(fd: i32, @ptr bytes: [u8], count: u64) -> i64 = "write"
            @indirect fn call(fp: u64) -> u64;
        } priv fn Host.hidden() {}
        pub service fh.Sub.Ctl { priv fn read() -> u64; }
        namespace fh.Sub; pub service fh.Sub.Local { priv fn ping(); }"#,
        ),
        (
            "attrs.blood",
            "namespace lib; trait Api {} trait Extra {} fn flag() {} fn cb() {} fn indirect() {} fn ptr() {}",
        ),
        (
            "use.blood",
            r#"
            namespace lib
            @Api(base: "/api", flag, on_err: cb) @Extra(n: 7) pub service Todos { fn ping(); }
            fn inside() { Host.read(); Host.hidden() }
            namespace other
            fn outside() { lib.Host.read() }
            namespace fh.Sub
            fn local() { Ctl.read(); Local.ping() }
        "#,
        ),
    ]);
    assert!(i.resolve("lib.Host.read").next().unwrap().is_restricted());
    assert_eq!(i.file_imports("ops.blood").count(), 0);
    assert!(!i.resolve("lib.Host.hidden").next().unwrap().is_restricted());
    let names: Vec<_> = i
        .file_named_imports("use.blood")
        .into_iter()
        .map(|imp| imp.symbol)
        .collect();
    assert_eq!(
        names,
        [
            "lib::Api",
            "lib::Extra",
            "lib::cb",
            "lib::Host",
            "lib::Host",
            "lib::Host::read",
            "fh::Sub::Ctl",
            "fh::Sub::Ctl::read",
            "fh::Sub::Local",
            "fh::Sub::Local::ping"
        ]
    );
}

#[test]
fn test_helpers_are_providers_only_for_tests_and_named_tests_are_not_calls() {
    let file = "app_tests.blood";
    let i = REGISTRY.test_index(&[
        (
            "main.blood",
            "fn fixture() {} namespace app; fn run() { fixture() }",
        ),
        (
            file,
            r#"namespace app
            priv fn fixture() {}
            priv service Host { fn get() }
            test "use helpers" { fixture(); Host.get() }
        "#,
        ),
        (
            "more_tests.blood",
            r#"namespace app; test "other" { fixture(); use_helpers() }"#,
        ),
    ]);
    assert_eq!(i.imports("main.blood"), [vec!["main.blood"]]);
    let calls = i.file_verification_imports(file);
    assert_eq!(i.resolve_import_targets(&calls[0]), [file]);
    assert!(i.resolve_import(&calls[1]).names[file].contains("app::Host::get"));
    let other = i.file_verification_imports("more_tests.blood");
    assert_eq!(i.resolve_import_targets(&other[0]), [file]);
    assert!(i.resolve_import_targets(&other[1]).is_empty());
}

#[test]
fn defaults_patterns_derivers_and_file_private_companions_use_item_scope() {
    let i = REGISTRY.test_index(&[
        ("root.blood", "fn helper() {}"),
        (
            "api.blood",
            "namespace app; struct T { value: u64 } priv fn T.helper() {} const MAX: u64 = 1",
        ),
        (
            "other.blood",
            r#"
            namespace app
            @deriver(std.meta.derive_eq) @attrs(std.meta.Attrs) @uses(std.meta.build) trait Key {}
            fn T.run(ui: u64, mask: u64 = ui.NONE) {
                helper()
                let MAX = 2
                match mask { MAX => true, _ => false }
            }
            fn build(T: u64) { let x = T { value: T } }
        "#,
        ),
        (
            "package.blood",
            r#"Package { name: "app" deps: [Dep { name: "ui" }] }"#,
        ),
    ]);
    let mut imports = i.file_imports("other.blood");
    for path in [
        "std.meta.derive_eq",
        "std.meta.Attrs",
        "std.meta.build",
        "ui.NONE",
    ] {
        i.assert_external(imports.next().unwrap(), path);
    }
    assert_eq!(
        i.resolve_import_targets(imports.next().unwrap()),
        ["root.blood"]
    );
    for path in ["MAX", "T"] {
        let usage = imports.next().unwrap();
        assert_eq!(usage.qualified, path);
        assert_eq!(i.resolve_import_targets(usage), ["api.blood"]);
    }
    assert!(imports.next().is_none());
}

#[test]
fn deriver_owners_and_expansions_do_not_search_a_dotted_traits_siblings() {
    let i = REGISTRY.test_index(&[
        ("root.blood", "trait Leaf {} trait Inner.Owner {}"),
        (
            "scope.blood",
            "namespace demo.Foo; trait Leaf {} trait Inner.Owner {} fn gen() {}",
        ),
        (
            "traits.blood",
            "namespace demo
            @deriver(expand_derives: [Leaf]) pub trait Foo.Group {}
            @deriver(gen, attr_owner: Inner.Owner) pub trait Foo.Child {}",
        ),
    ]);
    assert_eq!(
        i.imports("traits.blood"),
        [vec!["root.blood"], vec!["scope.blood"], vec!["root.blood"]]
    );
}

#[test]
fn package_names_and_wildcards_resolve_only_inside_the_workspace() {
    let file = "app/main.blood";
    let workspace = r#"Workspace { members: ["app", "pkg[1]/*"] }"#;
    let mut i = REGISTRY.test_index(&[
        ("workspace.blood", workspace),
        ("app/package.blood", r#"Package { name: "app" deps: [Dep { name: "lib" }] }"#),
        (file, "fn run() { lib.draw() }"),
        ("pkg[1]/lib/package.blood", r#"Package { name: "lib" batches: [Batch { include: ["pkg[1]/lib/*.blood"] }] unloaded: ["""
            pkg[1]/lib/\x6fld.blood
            """] }"#),
        ("pkg[1]/lib/draw.blood", "namespace lib; fn draw() {}"),
        ("pkg[1]/lib/old.blood", "namespace lib; fn draw() {}"),
        ("examples/lib/package.blood", r#"Package { name: "lib" }"#),
        ("examples/lib/draw.blood", "namespace lib; fn draw() {}"),
    ]);
    assert_eq!(i.imports(file), [vec!["pkg[1]/lib/draw.blood"]]);
    i.replace_file(
        "workspace.blood",
        &workspace.replace("pkg[1]/*", "examples/**"),
    );
    assert_eq!(i.imports(file), [vec!["examples/lib/draw.blood"]]);
}

#[test]
fn bare_names_prefer_private_siblings_over_public_dependencies() {
    let i = REGISTRY.test_index(&[
        (
            "workspace.blood",
            r#"Workspace { members: ["app", "lib"] }"#,
        ),
        (
            "app/package.blood",
            r#"Package { name: "app" deps: [Dep { name: "lib" }] }"#,
        ),
        ("lib/package.blood", r#"Package { name: "lib" }"#),
        (
            "lib/eq.blood",
            "namespace app; pub trait Eq {} pub service Clock { fn now(); }
             pub fn helper() -> u64 { 4 }",
        ),
        (
            "app/eq.blood",
            "namespace app; priv trait Eq {} priv service Clock { fn now(); }",
        ),
        (
            "app/use.blood",
            "namespace app; fn check<T: Eq>() needs { Clock } { Clock.now() }
             fn explicit<T: app.Eq>() needs { app.Clock } { app.Clock.now() }
             priv fn helper() -> u64 { 5 }
             pub fn local() -> u64 { helper() }
             namespace other
             pub fn app.read() -> u64 { helper() }",
        ),
    ]);
    let uses = i.imports("app/use.blood");
    assert_eq!(uses[..3], vec![vec!["app/eq.blood"]; 3]);
    assert_eq!(uses[3..6], vec![vec!["lib/eq.blood"]; 3]);
    assert_eq!(uses[6..], [vec!["app/use.blood"], vec!["lib/eq.blood"]]);
}

#[test]
fn full_item_paths_win_before_lookup_through_a_service() {
    let i = REGISTRY.test_index(&[
        ("api.blood", "namespace api; pub fn read() -> u64 { 7 }"),
        (
            "service.blood",
            "namespace p; pub service api { fn read() -> u64; fn write() }
             pub service cli { fn refuse() -> u64 }",
        ),
        (
            "caller.blood",
            r#"namespace p; pub fn run() { api.read(); api.write(); cli.refuse("oops") }"#,
        ),
    ]);
    assert_eq!(
        i.imports("caller.blood"),
        [vec!["api.blood"], vec!["service.blood"], vec![]]
    );
    i.assert_external(i.file_imports("caller.blood").last().unwrap(), "cli.refuse");
}

#[test]
fn member_lookup_starts_from_the_winning_item_not_a_nested_operation() {
    let i = REGISTRY.test_index(&[
        (
            "items.blood",
            "namespace api; pub fn read() -> u64 { 7 }
            namespace p; pub struct Config { port: u64 }
            priv const meter: Config = Config { port: 7 }",
        ),
        (
            "ops.blood",
            "pub service meter { fn port() -> u64 }
            namespace p; pub service Source { fn read() -> u64 }
            pub layer api: Source { fn read() -> u64 { 9 } }",
        ),
        (
            "caller.blood",
            "namespace p; fn run() { api.read(); meter.port }",
        ),
    ]);
    let names = i.import_names("caller.blood");
    assert_eq!(names[0]["items.blood"].as_deref().unwrap(), ["api::read"]);
    assert_eq!(names[1]["items.blood"].as_deref().unwrap(), ["p::meter"]);
    assert_eq!(i.imports("caller.blood"), vec![vec!["items.blood"]; 2]);
}

#[test]
fn service_assignments_use_item_scope_and_operations_capture_all_layer_state() {
    let i = REGISTRY.test_index(&[
        (
            "clock.blood",
            "namespace app; service Clock { fn now() -> u64; } const seed: u64 = 7",
        ),
        (
            "use.blood",
            "namespace app
            layer Fixed: Clock {
                fn now() -> u64 { seed }
                let initial: u64 = seed
                let seed: u64 = 1
                defer
                    note()
            }
            fn bind(Clock: u64) { provide { Clock = Fixed } { () } }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(
        i.file_imports("use.blood")
            .map(|s| (s.qualified.as_str(), s.start_line()))
            .collect::<Vec<_>>(),
        [
            ("Clock", 2),
            ("seed", 4),
            ("note", 7),
            ("Clock", 9),
            ("Fixed", 9)
        ]
    );
}

#[test]
fn constant_fields_and_declared_variants_take_precedence_over_a_package_prefix() {
    let i = REGISTRY.test_index(&[
        (
            "package.blood",
            r#"Package { name: "app" deps: [Dep { name: "http" }] }"#,
        ),
        (
            "model.blood",
            "namespace app; priv enum http { FetchRequest { x: u64 } }
             struct Outer {}
             struct Outer.Config { port: u64 } priv const cli: Outer.Config = Outer.Config { port: 7 }
             namespace modes; enum Mode { Off } priv const cli: Mode = Mode.Off
             namespace opaque; priv const cli: std.Option<u64> = std.Option.None
             namespace refined; type Port = u64 where self > 0
             priv const cli: Port = 1
             namespace app.http; pub struct engine {} pub enum Status { Ok }",
        ),
        (
            "use.blood",
            "namespace app; fn make() needs { cli.Host } fails { cli.Fault } { http.FetchRequest { x: 1 }; http.send(); cli.port; cli.Options {} }
             fn check_root() { let _ = cli.ROOT_CMD }
             namespace other; priv const cli: u64 = 0
             fn check_root() { let _ = cli.ROOT_CMD }
             namespace more; priv const cli: (u64, u64) = (0, 0)
             fn check_root() { let _ = cli.ROOT_CMD }
             namespace modes; fn check_root() { let _ = cli.ROOT_CMD }
             namespace opaque; fn check_root() { let _ = cli.ROOT_CMD }
             namespace refined
             fn check_root() { let _ = cli.ROOT_CMD }
             namespace app; fn nested() { http.engine.MAX_CLIPS; http.Status.Ok }",
        ),
    ]);
    let mut uses = i.file_imports("use.blood");
    i.assert_external(uses.next().unwrap(), "cli.Host");
    i.assert_external(uses.next().unwrap(), "cli.Fault");
    assert_eq!(
        i.resolve_import_targets(uses.next().unwrap()),
        ["model.blood"]
    );
    i.assert_external(uses.next().unwrap(), "http.send");
    assert_eq!(
        i.resolve_import_targets(uses.next().unwrap()),
        ["model.blood"]
    );
    i.assert_external(uses.next().unwrap(), "cli.Options");
    for _ in 0..6 {
        i.assert_external(uses.next().unwrap(), "cli.ROOT_CMD");
    }
    i.assert_external(uses.next().unwrap(), "http.engine.MAX_CLIPS");
    assert_eq!(
        i.resolve_import_targets(uses.next().unwrap()),
        ["model.blood"]
    );
}

#[test]
fn a_constant_must_supply_the_entire_path_to_shadow_an_external_package() {
    let i = REGISTRY.test_index(&[
        ("package.blood", r#"Package { name: "probe" deps: [Dep { name: "ui" }, Dep { name: "ui.layout" }] }"#),
        ("config.blood", "namespace probe; pub struct Config { engine: u64, layout: Layout }"),
        ("layout.blood", "namespace probe; pub struct Layout { width: u64 }"),
        ("values.blood", "namespace probe; priv const ui: Config = Config { engine: 0, layout: Layout { width: 1 } }"),
        ("read.blood", "namespace probe; fn read() { ui.engine.MAX_CLIPS; ui.layout.HEIGHT; ui.layout; ui.layout.width }"),
    ]);
    let mut sites = i.file_imports("read.blood");
    i.assert_external(sites.next().unwrap(), "ui.engine.MAX_CLIPS");
    i.assert_external(sites.next().unwrap(), "ui.layout.HEIGHT");
    for _ in 0..2 {
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["values.blood"]
        );
    }
}

#[test]
fn array_and_string_lengths_resolve_to_constants_not_packages() {
    let i = REGISTRY.test_index(&[
        (
            "values.blood",
            r#"namespace p
            pub const cli: [u64; 2] = [1, 2]
            pub const ws: str = "hey"
            pub struct Keys { keys: [u64; 2] }
            pub const bind: Keys = Keys { keys: [1, 2] }"#,
        ),
        (
            "read.blood",
            "namespace p; fn sizes() { cli.len; ws.len; bind.keys.len; cli.ROOT_CMD }",
        ),
    ]);
    let mut sites = i.file_imports("read.blood");
    for _ in 0..3 {
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["values.blood"]
        );
    }
    i.assert_external(sites.next().unwrap(), "cli.ROOT_CMD");
}

#[test]
fn standard_items_win_over_fields_of_a_shorter_constant() {
    let i = REGISTRY.test_index(&[
        ("values.blood", "namespace p
            pub struct Limits { MAX_PACK_BYTES: u64, MAX_VARINT_U64_BYTES: u64 }
            pub const bind: Limits = Limits { MAX_PACK_BYTES: 1, MAX_VARINT_U64_BYTES: 2 }
            pub struct Boxed { Bash: u64 }
            pub struct Args { ROOT_CMD: u64, Shell: Boxed }
            pub const cli: Args = Args { ROOT_CMD: 7, Shell: Boxed { Bash: 8 } }"),
        ("use.blood", "namespace p
            fn read() { bind.MAX_PACK_BYTES; bind.MAX_VARINT_U64_BYTES; bind.MAX_PACK_BYTES.to_u32(); cli.ROOT_CMD; cli.Shell.Bash }"),
    ]);
    let mut sites = i.file_imports("use.blood");
    for name in [
        "bind.MAX_PACK_BYTES",
        "bind.MAX_VARINT_U64_BYTES",
        "bind.MAX_PACK_BYTES.to_u32",
        "cli.ROOT_CMD",
        "cli.Shell.Bash",
    ] {
        i.assert_external(sites.next().unwrap(), name);
    }
}

#[test]
fn calls_resolve_constant_receivers_unless_the_complete_function_exists() {
    let i = REGISTRY.test_index(&[
        ("std/num.blood", "pub const std.u32.MAX: u32 = 4294967295"),
        (
            "values.blood",
            r#"namespace p
            pub const cli: str = "abc"
            pub const bind: str = "abc"
            pub struct Refs { name: str }
            pub const ws: Refs = Refs { name: "abc" }"#,
        ),
        (
            "read.blood",
            r#"namespace p
            fn run() {
                cli.starts_with("a")
                ws.name.starts_with("a")
                (bind).starts_with("a")
                cli.refuse("oops")
                bind.varint_len(0)
                std.u32.MAX.to_u64()
            }"#,
        ),
    ]);
    let mut sites = i.file_imports("read.blood");
    for _ in 0..3 {
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["values.blood"]
        );
    }
    i.assert_external(sites.next().unwrap(), "cli.refuse");
    i.assert_external(sites.next().unwrap(), "bind.varint_len");
    assert_eq!(
        i.resolve_import_targets(sites.next().unwrap()),
        ["std/num.blood"]
    );
}

#[test]
fn generic_record_fields_follow_the_constants_type_arguments() {
    let i = REGISTRY.test_index(&[
        ("types.blood", "namespace probe
            pub struct Port { port: u64 }
            pub struct Wrap<str = Port> { inner: str }
            pub struct Outer<T> { middle: Wrap<T> }"),
        ("values.blood", "namespace probe
            priv const cli: Wrap<Port> = Wrap<Port> { inner: Port { port: 7 } }
            priv const bind: Outer<Port> = Outer<Port> { middle: cli }
            priv const ws: Wrap = Wrap { inner: Port { port: 9 } }"),
        ("read.blood", "namespace probe; fn read() { cli.inner.port; bind.middle.inner.port; ws.inner.port; cli.inner.NO_PORT }"),
    ]);
    let mut sites = i.file_imports("read.blood");
    for _ in 0..3 {
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["values.blood"]
        );
    }
    i.assert_external(sites.next().unwrap(), "cli.inner.NO_PORT");
}

#[test]
fn dependency_calls_retain_their_explicit_type_owners() {
    let i = REGISTRY.test_index(&[
        (
            "workspace.blood",
            r#"Workspace { members: ["app", "lib"] }"#,
        ),
        (
            "app/package.blood",
            r#"Package { name: "app", deps: [Dep { name: "lib" }] }"#,
        ),
        ("lib/package.blood", r#"Package { name: "lib" }"#),
        (
            "lib/values.blood",
            "namespace lib; pub type Percent = u32 where self <= 100
            pub enum Mode { On, Off }
            pub fn Mode.flag(m: Mode) -> bool { m is .On }",
        ),
        (
            "app/cases.blood",
            "namespace p
            pub fn accepted(n: u32) -> bool { lib.Percent.check(n) is .Some(_) }
            pub fn enabled() -> bool { lib.Mode.On.flag() }",
        ),
    ]);
    let names = i.import_names("app/cases.blood");
    assert_eq!(
        names[0]["lib/values.blood"].as_deref().unwrap(),
        ["lib::Percent"]
    );
    assert_eq!(
        names[1]["lib/values.blood"].as_deref().unwrap(),
        ["lib::Mode"]
    );
}

#[test]
fn static_references_respect_packages_locals_and_inline_tests() {
    let app = "app/main.blood";
    let api = "namespace lib; service Data { fn get() -> i32 }";
    let i = REGISTRY.test_index(&[
        (
            "app/package.blood",
            r#"Package {
            name: "app"
            deps: [Dep { name: "lib", source: . Path { path: "../lib" } }, Dep { name: "ui", source: .Blood }]
            test_deps: [Dep { name: "verify", source: .Blood }]
        }"#,
        ),
        ("lib/package.blood", r#"Package { name: "lib" }"#),
        ("lib/api.blood", api),
        ("examples/api.blood", api),
        (
            "app/util.blood",
            "namespace app; priv fn local() -> i32 { 1 } fn ui() {}",
        ),
        (
            app,
            r#"
            namespace app
            fn run() { local(); lib.Data.get(); ui.draw() }
            fn shadow(lib: i32) { lib.Data.get(); let ui = 1; ui.draw() }
            fn collect(xs: [i32]) { [ui.draw() for ui in xs] }
            fn steps() -> i32 { loop (ui: i32 = 0, end: i32 = ui.draw()) { break ui + end } }
            test "draw" { verify.check(run()) }
        "#,
        ),
    ]);
    assert_eq!(i.build_units().len(), 2);
    assert_eq!(
        i.imports(app),
        [
            vec!["app/util.blood"],
            vec!["lib/api.blood"],
            vec![],
            vec![]
        ]
    );
    assert_eq!(
        i.import_names(app)[1]["lib/api.blood"].as_deref().unwrap(),
        ["lib::Data", "lib::Data::get"]
    );
    i.assert_external(i.file_imports(app).last().unwrap(), "ui.draw");
    let mut tests = i.file_inline_test_imports(app);
    i.assert_external(tests.next().unwrap(), "verify.check");
    assert_eq!(i.resolve_import_targets(tests.next().unwrap()), [app]);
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
    assert_eq!(
        i.imports("caller.blood"),
        [vec!["std/a.blood"], vec!["b.blood"]]
    );
    assert_eq!(i.imports("b.blood"), [vec!["std/a.blood"]]);
    i.replace_file("package.blood", &package.replace("std", "lib"));
    assert_eq!(i.resolve("std.g").count(), 0);
    assert_eq!(i.resolve("std.item.new").count(), 0);
    assert_eq!(i.resolve("std.f").count(), 1);
    i.assert_external(i.file_imports("caller.blood").nth(1).unwrap(), "std.g");
    i.replace_file("package.blood", r#"Package { name: "std" }"#);
    assert_eq!(i.resolve("std.g").count(), 1);
}

#[test]
fn standalone_package_paths_start_at_the_manifest_not_the_checkout() {
    let i = REGISTRY.test_index(&[
        (
            "std/demo/package.blood",
            "Package { // app\r name: \"demo\" }",
        ),
        (
            "std/demo/api.blood",
            "// exported\rpub fn answer() -> u64 { 42 }",
        ),
        (
            "std/demo/use.blood",
            "namespace client; fn run() -> u64 { answer() }",
        ),
    ]);
    assert_eq!(i.resolve("std.answer").count(), 0);
    assert_eq!(
        i.imports("std/demo/use.blood"),
        [vec!["std/demo/api.blood"]]
    );
}

#[test]
fn implicit_std_is_local_to_each_workspace_including_inferred_test_batches() {
    let tests = "nested/std/value_tests.blood";
    let workspace = r#"Workspace { members: ["std", "app"] }"#;
    let package = r#"Package { name: "std" }"#;
    let i = REGISTRY.test_index(&[
        ("workspace.blood", workspace),
        ("std/package.blood", package),
        ("std/value.blood", "fn value() {}"),
        ("nested/workspace.blood", workspace),
        ("nested/std/package.blood", package),
        ("nested/std/value.blood", "fn value() {}"),
        (tests, r#"test "read" { value() }"#),
        ("nested/app/package.blood", r#"Package { name: "app" }"#),
        ("nested/app/main.blood", "fn main() { std.value() }"),
    ]);
    assert_eq!(
        i.resolve_verification_target_in(Some(tests), "std.read")
            .len(),
        1
    );
    let call = &i.file_verification_imports(tests)[0];
    assert_eq!(i.resolve_import_targets(call), ["nested/std/value.blood"]);
    assert_eq!(
        i.imports("nested/app/main.blood"),
        [vec!["nested/std/value.blood"]]
    );
}

#[test]
fn standard_testing_names_retry_the_other_public_spelling_on_a_miss() {
    let file = "main.blood";
    let mut i = REGISTRY.test_index(&[
        ("asserts.blood", "namespace std.test; pub fn eq() {}"),
        (
            "helpers.blood",
            "namespace std.testing; pub fn fail_now() {}",
        ),
        (
            file,
            r#"test "aliases" { std.testing.eq(); std.test.fail_now() }"#,
        ),
    ]);
    {
        let mut sites = i.file_inline_test_imports(file);
        assert!(
            i.resolve_import(sites.next().unwrap()).names["asserts.blood"]
                .contains("std::test::eq")
        );
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["helpers.blood"]
        );
    }
    i.replace_file("helpers.blood", "namespace std.testing; pub fn eq() {}");
    assert_eq!(
        i.resolve_import_targets(i.file_inline_test_imports(file).next().unwrap()),
        ["helpers.blood"]
    );
}

#[test]
fn standard_namespaces_and_nested_package_boundaries() {
    let i = REGISTRY.test_index(&[
        (
            "package.blood",
            r#"((Package { name: "app" deps: ([(Dep { name: (("ui")), source: (.Blood) }), Dep { name: "ui.tokens" }]) }))"#,
        ),
        (
            "main.blood",
            "struct ui {}
             fn cli(theme: ui.tokens.Theme, window: ui.Window) { ui.draw(); cli.report(); bind.check(); ws.open() }
             fn run() {
                 std.os.filter { s, mut o => std.bytes.each_line(s, mut o) { ln, mut out => out.push_bytes(ln) } } ?
                 std.os.filter{s, mut o => o.push_bytes(s)}?
                 0
             }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    let mut uses = i.file_imports("main.blood");
    let theme = i.resolve_import(uses.next().unwrap());
    let import = &theme.external[0].import;
    assert!(import.matches_declared("ui.tokens"));
    assert!(!import.matches_declared("ui"));
    for expected in [
        "ui.Window",
        "ui.draw",
        "cli.report",
        "bind.check",
        "ws.open",
        "std.os.filter",
        "std.bytes.each_line",
        "std.os.filter",
    ] {
        i.assert_external(uses.next().unwrap(), expected);
    }
    assert!(uses.next().is_none());
}

#[test]
fn builtin_type_heads_are_not_packages_but_their_arguments_can_be() {
    let i = REGISTRY.test_index(&[
        (
            "package.blood",
            r#"Package { name: "app" deps: [Dep { name: "buf" }, Dep { name: "simd" }] }"#,
        ),
        (
            "main.blood",
            "fn read(a: buf<buf.Token>, b: simd<f32, 4>, c: simd.Pair<u8>) {}",
        ),
    ]);
    let mut uses = i.file_imports("main.blood");
    i.assert_external(uses.next().unwrap(), "buf.Token");
    i.assert_external(uses.next().unwrap(), "simd.Pair");
    assert!(uses.next().is_none());
}

#[test]
fn stored_function_binders_are_not_type_names() {
    let i = REGISTRY.test_index(&[
        ("model.blood", "pub struct r#mut {} pub struct r#move {}"),
        (
            "use.blood",
            "fn pass(f: fn(mut u64, move u64) -> ()) {}
                       fn names(f: fn(r#mut, r#move) -> ()) {}",
        ),
    ]);
    assert_eq!(
        i.imports("use.blood"),
        [vec!["model.blood"], vec!["model.blood"]]
    );
    assert!(i.file_imports("use.blood").all(|s| s.start_line() == 2));
}

#[test]
fn escaped_primitives_only_select_a_declaration_when_qualified() {
    let i = REGISTRY.test_index(&[
        ("model.blood", "namespace foo; pub struct r#u64 { x: str }"),
        (
            "use.blood",
            "namespace foo
             pub fn pick(x: r#u64) -> r#u64 { x }
             pub fn data(move x: foo.r#u64) -> str { x.x }",
        ),
    ]);
    assert_eq!(i.imports("use.blood"), [vec!["model.blood"]]);
    assert_eq!(i.file_imports("use.blood").next().unwrap().start_line(), 3);
}

#[test]
fn trait_heads_use_item_lookup_even_when_the_name_is_generic_or_primitive() {
    let file = "impl.blood";
    let i = REGISTRY.test_index(&[
        (
            "traits.blood",
            "namespace p; pub trait T {} pub trait str {}",
        ),
        (
            file,
            "namespace p
            impl<T> T for [T] {}
            impl str for u64 {}
            fn keep<S: str>(move x: S) -> S { x }
            fn keep2<S: r#str>(move x: S) -> S { x }
            fn ordinary(x: str) {}",
        ),
    ]);
    let sites: Vec<_> = i
        .file_imports(file)
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(sites, [2, 3, 4, 5]);
    assert_eq!(i.imports(file), vec![vec!["traits.blood"]; 4]);
}

#[test]
fn layer_services_and_service_defaults_use_item_lookup() {
    let i = REGISTRY.test_index(&[
        (
            "services.blood",
            "namespace p
            pub service r#str { fn now() -> u64 }
            pub service Counter default r#u64 { fn get() -> u64 }",
        ),
        (
            "layers.blood",
            "namespace p; pub layer r#u64: Counter, r#str {
            fn get() -> u64 { 2 }
            fn now() -> u64 { 1 }
        }",
        ),
    ]);
    assert_eq!(i.imports("services.blood"), [vec!["layers.blood"]]);
    assert_eq!(i.imports("layers.blood"), vec![vec!["services.blood"]; 2]);
}

#[test]
fn grouped_bundle_entries_keep_their_reference_positions() {
    let i = REGISTRY.test_index(&[
        (
            "providers.blood",
            "namespace p
            pub layer Wall: Clock { fn now() -> u64 { 123 } }
            pub layer Timer: Ticker { fn tick() -> u64 { 321 } }",
        ),
        (
            "host.blood",
            "namespace p
            pub layer Clocks = {
                (Wall)
                ((p.Timer))
            }
            pub bundle Modern = { ((Wall)), (Timer) }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(i.imports("host.blood"), vec![vec!["providers.blood"]; 4]);
    assert_eq!(i.file_imports("host.blood").nth(1).unwrap().start_line(), 4);
}

#[test]
fn grouped_trait_service_and_default_heads_preserve_arguments_and_member_anchors() {
    let file = "impl.blood";
    let i = REGISTRY.test_index(&[
        (
            "api.blood",
            "namespace p; pub trait Draw<T> { fn draw(x: Self) -> u64 }
            pub service Clock { fn now() -> u64 }
            pub service Extra default ((Live)) { fn score() -> u64 }",
        ),
        (
            file,
            "namespace p
            layer Live: (Clock), ((Extra)) {
                fn now() -> u64 { 1 }
                fn score() -> u64 { 2 }
            }
            impl<T> ((Draw<T>)) for (T, u32) { fn draw(x: Self) -> u64 { 3 } }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(i.resolve("p.Live.score").count(), 1);
    assert_eq!(i.resolve("p.Draw_for_tuple2_T_u32.draw").count(), 1);
    assert_eq!(i.imports(file), vec![vec!["api.blood"]; 3]);
    assert_eq!(i.imports("api.blood"), [vec![file]]);
}

#[test]
fn generic_types_shadow_only_their_own_scope() {
    let i = REGISTRY.test_index(&[
        ("pose.blood", "namespace app; struct Pose {}"),
        (
            "api.blood",
            "namespace api; fn pick<T>(_x: T) -> u64 { 7 } const COUNT: u64 = 7",
        ),
        (
            "bound.blood",
            "namespace app; trait Default { fn default() -> Self }",
        ),
        (
            "scene.blood",
            r#"
            namespace app
            fn keep<Pose>(p: Pose) -> Pose { p }
            fn create<Pose: Default>() -> Pose { Pose.default() }
            fn show(Pose: i32, other: Pose) {}
            fn read<api>(_x: api) -> u64 { api.pick<u64>(7) + api.COUNT }
            fn grouped<api>(_x: api) -> u64 { (api<u64>.pick)(7) }
        "#,
        ),
    ]);
    assert_eq!(
        i.imports("scene.blood"),
        [
            vec!["bound.blood"],
            vec!["pose.blood"],
            vec!["api.blood"],
            vec!["api.blood"],
            vec!["api.blood"]
        ]
    );
}

#[test]
fn forwarded_failure_markers_are_not_references_to_a_type_named_e() {
    let i = REGISTRY.test_index(&[
        ("error.blood", "namespace app; struct E {}"),
        ("fault.blood", "namespace app; struct Fault {}"),
        (
            "run.blood",
            r#"
            namespace app
            fn run(f: || -> bool fails E) -> bool fails E { f()? }
            fn forward(f: (() -> bool fails E)) -> bool fails { E, Fault } { f()? }
            fn plain() fails { E } { fail E {} }
            service Runner { fn apply(f: () -> bool fails E) fails { E } }
        "#,
        ),
    ]);
    assert_eq!(
        i.imports("run.blood"),
        [
            vec!["fault.blood"],
            vec!["error.blood"],
            vec!["error.blood"],
            vec!["error.blood"]
        ]
    );
}

#[test]
fn a_newline_before_pattern_alternatives_does_not_start_a_closure() {
    let i = REGISTRY.test_index(&[
        ("limits.blood", "pub const LIMIT: u64 = 2"),
        (
            "check.blood",
            "fn accepts(n: u64) -> bool { n is 1\n|LIMIT|3 }",
        ),
    ]);
    assert_eq!(i.imports("check.blood"), [vec!["limits.blood"]]);
}

#[test]
fn handlers_after_is_are_outside_even_the_last_pattern_alternative() {
    let i = REGISTRY.test_index(&[
        ("policy.blood", "pub fn allowed(v: bool) -> bool { v }"),
        (
            "check.blood",
            "fn check() -> bool { read(false)? is true catch { _ => allowed(false) } }
            fn either() -> bool { read(false)? is true | false catch { _ => allowed(true) } }
            fn negative() -> bool { num(false)? is -1 catch { _ => allowed(false) } }
            fn chain(m: Option<bool>) -> bool {
                m is .Some(allowed) && num(allowed)? is 1 catch {
                    _ => allowed(true)
                }
            }
            fn nested(m: Option<bool>) -> bool {
                if (m is .Some(allowed) &&
                    apply(false) |v: bool| num(v)? is 1 catch { _ => true }) {
                    allowed
                } else { false }
            }
            fn check_try(m: Option<bool>, expected: Result<i64, Fault>) -> bool {
                m is .Some(allowed) && num(allowed)? == 1 &&
                    expected == try num(allowed) catch { _ => allowed(true) }
            }",
        ),
    ]);
    let sites: Vec<_> = i
        .file_imports("check.blood")
        .filter(|s| i.resolve_import_targets(s) == ["policy.blood"])
        .map(ael_ast::SymbolSpan::start_line)
        .collect();
    assert_eq!(sites, [1, 2, 3, 6, 17]);
}

#[test]
fn comparisons_after_is_are_outside_the_pattern() {
    let i = REGISTRY.test_index(&[
        ("policy.blood", "pub fn allowed(v: bool) -> bool { v }"),
        (
            "check.blood",
            "fn same(v: bool) -> bool { v is true == allowed(v) }",
        ),
    ]);
    assert_eq!(i.imports("check.blood"), [vec!["policy.blood"]]);
}

#[test]
fn a_multiline_destructuring_pattern_still_binds_its_fields() {
    let i = REGISTRY.test_index(&[
        ("point.blood", "pub struct Point { n: u64 }"),
        ("data.blood", "pub const n: u64 = 123"),
        (
            "read.blood",
            "fn read(p: Point) -> u64 { match p { Point\n { n } => n } }",
        ),
    ]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
    assert_eq!(
        i.imports("read.blood"),
        [vec!["point.blood"], vec!["point.blood"]]
    );
}

#[test]
fn positional_patterns_only_reference_an_explicit_owner() {
    let i = REGISTRY.test_index(&[
        (
            "model.blood",
            "enum Msg { Value(i32), Other(i32) } struct Value {} fn n() {}",
        ),
        (
            "use.blood",
            "fn read(msg: Msg) -> i32 { match msg { Value(n) => n, Msg.Other(n) => n } }",
        ),
    ]);
    let uses: Vec<_> = i
        .file_imports("use.blood")
        .map(|s| s.qualified.as_str())
        .collect();
    assert_eq!(uses, ["Msg", "Msg.Other"]);
}

#[test]
fn pattern_heads_and_interpolated_constants_are_uses_but_binders_are_not() {
    let i = REGISTRY.test_index(&[
        (
            "model.blood",
            r#"
            namespace app
            struct Fault { detail: i32 }
            const LIMIT: i32 = 3
            const X: i32 = 1
            fn sec() -> i32 { 1 }
            fn detail() {}
        "#,
        ),
        (
            "use.blood",
            r#"
            namespace app
            fn run(x: i32) {
                let X = 2
                if x is .Some(sec) && sec > 0 { "$sec $X $LIMIT" } else { sec() }
                let pass = !(x is .Some(sec)) || sec < 2 || sec == 3
                match x { LIMIT => 1, _ => 0 }
                try { 1 } catch { Fault { detail } => detail }
                return (x is .Some(sec)) && sec > 0
            }
            fn ok(x: i32) -> bool { x is .Some(sec) && sec > 0 }
            fn otherwise(skip: bool, x: Option<u64>) -> bool {
                if skip { true } else { x is .Some(sec) && sec > 0 }
            }
            fn grouped(x: i32) -> bool { {{ x is .Some(sec); }} && sec > 0 }
            fn fallback(x: i32) -> bool { x is .Some(sec) || sec() > 0 }
            fn filtered(xs: [Option<i32>]) { [sec for x in xs if (x is .Some(sec)) && sec > 0] }
            fn check(pair: (i32, i32)) -> i32 {
                let (_, LIMIT) = pair else { return 0 }
                LIMIT
            }
            fn matches(f: Fault) -> i32 {
                let Fault { detail: LIMIT } = f else { return 0 }
                LIMIT
            }
        "#,
        ),
        (
            "assert.blood",
            "namespace app\nfn require(n: i32) -> i32 {\n    let assert LIMIT = n\n    LIMIT\n}",
        ),
    ]);
    let uses: Vec<_> = i
        .file_imports("use.blood")
        .map(|s| s.qualified.as_str())
        .collect();
    assert_eq!(
        uses,
        [
            "LIMIT", "sec", "LIMIT", "Fault", "Option", "sec", "Option", "LIMIT", "LIMIT", "Fault",
            "Fault", "LIMIT", "LIMIT"
        ]
    );
    assert_eq!(i.resolve("app.require").count(), 1);
    assert!(
        i.parse_recovery_summaries()
            .all(|(file, _)| file != "assert.blood")
    );
    assert_eq!(
        i.imports("assert.blood"),
        [vec!["model.blood"], vec!["model.blood"]]
    );
}

#[test]
fn multiline_byte_and_c_strings_are_opaque_and_keep_their_bytes() {
    let file = "check.blood";
    let code = r#"test "payload" {
        assert b"x
${PORT + 2}".len() == 13u64
        let _ = c"start
  \"quoted\""
        done()
    }"#;
    let mut i = REGISTRY.test_index(&[(file, code)]);
    let before = i.file_test_entries(file)[0].body_hash().unwrap().to_owned();
    i.replace_file(file, &code.replace("PORT + 2", "PORT+2"));
    assert_ne!(i.file_test_entries(file)[0].body_hash().unwrap(), before);
    let uses: Vec<_> = i
        .file_inline_test_imports(file)
        .map(|s| (s.qualified.as_str(), s.start_line()))
        .collect();
    assert_eq!(uses, [("done", 6)]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn nested_block_strings_preserve_literal_comments_and_outer_references() {
    let file = "nested.blood";
    let code = r#"test "nested" {
        let s = """
        ${"""
            // red
            """}
        $END
        """
        assert s == "// red\nend"
    }"#;
    let mut i = REGISTRY.test_index(&[(file, code), ("value.blood", r#"const END: str = "end""#)]);
    let before = i.file_test_entries(file)[0].body_hash().unwrap().to_owned();
    i.replace_file(file, &code.replacen("red", "blue", 1));
    assert_ne!(i.file_test_entries(file)[0].body_hash().unwrap(), before);
    let site = i.file_inline_test_imports(file).next().unwrap();
    assert_eq!(site.start_line(), 6);
    assert_eq!(i.resolve_import_targets(site), ["value.blood"]);
    assert_eq!(i.parse_recovery_summaries().count(), 0);
}

#[test]
fn block_strings_resolve_interpolations_at_the_original_locations() {
    let code = r##"
        namespace page
        fn render(width: i32) -> str {
            """
            {"title":"$TITLE","width":$width,"escaped":"$$TITLE"}
            <h1>${shop.render("}", width)}</h1>
            "${shop.render(r"C:\", width)}"
            ${{ let n = fail
                n }}
            """
        }
        test "title" {
            let text = """
            $TITLE ${1 + 2} ${use_it(gw<u64>)}
            """
        }
    "##;
    let mut i = REGISTRY.test_index(&[
        ("page.blood", code),
        (
            "title.blood",
            "namespace page; const TITLE: str = \"Store\"; const fail: u64 = 7; const n: u64 = 1",
        ),
        (
            "shop.blood",
            "namespace shop; fn render(text: str, width: i32) -> str { text }",
        ),
    ]);
    let uses: Vec<_> = i
        .file_imports("page.blood")
        .map(|s| (s.start_line(), &code[s.bytes.start..s.bytes.end]))
        .collect();
    assert_eq!(
        uses,
        [
            (5, "$TITLE"),
            (6, "shop.render"),
            (7, "shop.render"),
            (8, "fail")
        ]
    );
    assert_eq!(
        i.imports("page.blood"),
        [
            vec!["title.blood"],
            vec!["shop.blood"],
            vec!["shop.blood"],
            vec!["title.blood"]
        ]
    );
    let hash = i.file_test_entries("page.blood")[0]
        .body_hash()
        .unwrap()
        .to_owned();
    i.replace_file(
        "page.blood",
        &format!("{}\nfn incomplete(", code.replace("1 + 2", "1+2")),
    );
    assert_eq!(
        i.file_test_entries("page.blood")[0].body_hash(),
        Some(hash.as_str())
    );
    assert_eq!(i.file_inline_test_imports("page.blood").count(), 3);
}

#[test]
fn quotes_link_written_globals_and_splices_keep_local_scope() {
    let i = REGISTRY.test_index(&[
        ("helper.blood", "namespace demo; fn helper() {}"),
        (
            "args.blood",
            "namespace demo; fn args() {} fn build() {} fn total() {} const LIMIT: u64 = 8",
        ),
        (
            "gen.blood",
            r#"
            namespace demo
            fn make(helper: Def, args: Args) {
                quote { demo.helper(..$args) }
                quote { helper(..$(build(args))) }
                quote { let total: $helper = $args; total }
                quote { let total: $helper = $args; $(total()) }
                quote { match $args { total if total > $LIMIT => total, _ => $args } }
                quote { match $args { $LIMIT: i32 => 1 } }
                quote { $($LIMIT) }
                $LIMIT
            }
            "#,
        ),
    ]);
    let written: Vec<_> = i
        .file_imports("gen.blood")
        .map(|s| s.qualified.as_str())
        .collect();
    assert_eq!(
        written,
        [
            "Def",
            "Args",
            "demo.helper",
            "helper",
            "build",
            "total",
            "LIMIT"
        ]
    );
}

#[test]
fn written_variant_types_resolve_only_to_enums_that_declare_them() {
    let i = REGISTRY.test_index(&[
        (
            "package.blood",
            r#"Package { name: "probe", deps: [Dep { name: "ui" }] }"#,
        ),
        (
            "state.blood",
            "namespace probe; pub enum State { Open, Closed } priv enum ui { Off }",
        ),
        (
            "slot.blood",
            "namespace probe
            pub struct OpenSlot { state: State.Open }
            pub trait Observer { fn see(x: Self, state: probe.State.Closed) }
            pub struct Screen { body: ui.Widget }",
        ),
    ]);
    let mut sites = i.file_imports("slot.blood");
    for _ in 0..2 {
        assert_eq!(
            i.resolve_import_targets(sites.next().unwrap()),
            ["state.blood"]
        );
    }
    i.assert_external(sites.next().unwrap(), "ui.Widget");
}

#[test]
fn qualified_declarations_see_siblings_and_variant_uses_name_the_enum() {
    let file = "submit.blood";
    let i = REGISTRY.test_index(&[
        ("api.blood", "namespace api; fn validate() {}"),
        ("root.blood", "fn validate() {}"),
        ("publish.blood", "pub fn api.publish() { validate() }"),
        (
            "status.blood",
            "namespace lib; enum Status { Open, Closed }",
        ),
        ("cart.blood", "namespace app; fn Cart.helper() {}"),
        ("model.blood", "namespace app; struct Cart {}"),
        (
            file,
            r#"
            namespace app
            pub fn api.submit() { validate(); lib.Status.Open }
            pub fn Cart.total() { helper() }
        "#,
        ),
    ]);
    assert_eq!(
        i.imports(file),
        [
            vec!["api.blood"],
            vec!["status.blood"],
            vec!["cart.blood", "model.blood"]
        ]
    );
    assert_eq!(i.imports("publish.blood"), [vec!["root.blood"]]);
    assert_eq!(
        i.file_imports("publish.blood")
            .next()
            .unwrap()
            .imported_module(),
        "validate"
    );
    assert_eq!(
        i.file_imports(file).next().unwrap().imported_module(),
        "validate"
    );
    let names: Vec<_> = i
        .file_named_imports(file)
        .into_iter()
        .map(|imp| imp.symbol)
        .collect();
    assert_eq!(
        names,
        [
            "lib::Status",
            "api::validate",
            "app::Cart",
            "app::Cart::helper"
        ]
    );
}

#[test]
fn lowercase_companion_cycles_resolve_their_dependencies_first() {
    let mut items = [
        "namespace a.z; pub struct a.z.a.z {}",
        "namespace a.z.a; pub struct z.a {}",
        "namespace z; pub struct a.z.a.z.a {}",
        "namespace z.a; pub struct z.a.z.a.z {}",
    ];
    let forward = items.join("\n");
    items.reverse();
    for source in [forward, items.join("\n")] {
        let i = REGISTRY.test_index(&[("cycle.blood", &source)]);
        for name in ["a.z.a.z.a", "a.z.a.z.a.z", "z.a", "z.a.z.a.z"] {
            assert_eq!(i.resolve(name).count(), 1, "{name}");
        }
    }
}

#[test]
fn nested_companions_use_final_owner_visibility_and_their_own_lexical_boundary() {
    let private = "namespace app; pub struct Wrap {} priv struct app.Wrap.Inner {}";
    let child = "namespace app.Wrap; pub fn app.Wrap.Inner.ping() -> u64 { 1 }";
    let mut i = REGISTRY.test_index(&[("owner.blood", private), ("child.blood", child)]);
    assert_eq!(i.resolve("ping").next().unwrap().kind(), Function);
    i.insert("unrelated.blood", "fn unrelated() {}");
    assert_eq!(i.resolve("ping").next().unwrap().kind(), Function);
    i.replace_file("owner.blood", &private.replace("priv", "pub"));
    let ping = i.resolve("Inner.ping").next().unwrap();
    assert_eq!(ping.kind(), Method);
    assert_eq!(ping.qualified, "Inner::ping");
    i.replace_file("owner.blood", private);
    assert_eq!(i.resolve("ping").next().unwrap().kind(), Function);
}

#[test]
fn companion_identity_follows_the_declared_owner_across_files_and_edits() {
    let file = "factory.blood";
    let code = "namespace app; fn zero() -> u64 { 0 } fn app.Pair.zero() -> u64 { 1 }";
    let mut i = REGISTRY.test_index(&[(file, code)]);
    let owner = "namespace app; struct Pair {}";
    i.insert("types.blood", owner);
    assert_eq!(i.resolve("zero").count(), 1);
    assert_eq!(i.resolve("app.Pair.zero").next().unwrap().kind(), Method);
    i.remove_file("types.blood");
    assert_eq!(i.resolve("app.Pair.zero").next().unwrap().kind(), Function);
    i.replace_file(file, &format!("{code} {owner}"));
    assert_eq!(i.resolve("zero").count(), 1);
    assert_eq!(i.resolve("Pair.zero").next().unwrap().kind(), Method);
}

#[test]
fn private_namespace_siblings_become_file_only_when_a_type_owns_the_name() {
    let caller = "caller.blood";
    let mut i = REGISTRY.test_index(&[
        (
            "helpers.blood",
            "namespace a; priv fn a.sub.free_helper() -> u64 { 3 }",
        ),
        (
            caller,
            "namespace a.sub; pub fn read() -> u64 { free_helper() }",
        ),
    ]);
    assert_eq!(i.imports(caller), [vec!["helpers.blood"]]);
    i.insert("owner.blood", "namespace a; pub struct sub {}");
    assert_eq!(i.imports(caller), [Vec::<&str>::new()]);
    i.remove_file("owner.blood");
    assert_eq!(i.imports(caller), [vec!["helpers.blood"]]);
}

#[test]
fn explicit_companions_keep_their_type_and_recursive_calls_keep_their_target() {
    let caller = "namespace shop; fn run() { (\n  cart).open(); cart.check() }";
    let i = REGISTRY.test_index(&[
        ("model.blood", "namespace shop; struct cart {}"),
        ("factory.blood", "pub fn shop.cart.open() {}"),
        ("caller.blood", caller),
        (
            "other.blood",
            "namespace shop.cart; fn check() {} namespace shop.api; fn f() {}",
        ),
        ("self.blood", "namespace shop; fn api.f() { api.f() }"),
    ]);
    assert_eq!(
        i.imports("caller.blood"),
        [vec!["factory.blood", "model.blood"], vec!["other.blood"]]
    );
    let first = i.file_imports("caller.blood").next().unwrap();
    assert_eq!(first.start_line(), 2);
    assert_eq!(first.bytes.start, caller.find("cart").unwrap());
    assert_eq!(i.imports("self.blood"), [vec!["self.blood"]]);
    let owner = i.resolve_scoped(&Default::default(), "shop.cart");
    assert_eq!(owner.len(), 1);
    assert_eq!(owner[0].kind(), Struct);
}

#[test]
fn git_subdirectories_do_not_select_local_packages_with_the_same_name() {
    let app = r#"Package { name: "app" deps: [Dep { name: "lib" r#source: .Git { url: "https://example.org/lib" tag: "v1" path: "lib" } }] }"#;
    let mut i = REGISTRY.test_index(&[
        ("workspace.blood", r#"Workspace { members: [".", "lib"] }"#),
        ("package.blood", app),
        ("app.blood", "fn main() { lib.run() }"),
        ("lib/package.blood", r#"Package { name: "lib" }"#),
        ("lib/api.blood", "namespace lib; fn run() {}"),
    ]);
    i.assert_external(i.file_imports("app.blood").next().unwrap(), "lib.run");
    i.replace_file("package.blood", r#"Package { name: "app" deps: [Dep { name: "lib" source: DepSource . Path { path: "lib" } }] }"#);
    assert_eq!(i.imports("app.blood"), [vec!["lib/api.blood"]]);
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
fn unlisted_workspace_root_only_supplies_grants() {
    let listed = r#"Workspace { members: [".", "app"] }"#;
    let mut i = REGISTRY.test_index(&[
        ("workspace.blood", listed),
        ("package.blood", r#"Package { name: "root" }"#),
        ("example.blood", "namespace demo; pub fn run() {}"),
        ("app/package.blood", r#"Package { name: "app" }"#),
        ("app/main.blood", "namespace demo; pub fn run() {}"),
    ]);
    assert_eq!(i.resolve("demo.run").count(), 2);
    i.replace_file("workspace.blood", r#"Workspace { members: ["app"] }"#);
    assert_eq!(i.build_units().len(), 1);
    assert_eq!(i.role("example.blood"), Some(Role::Irrelevant));
    assert_eq!(i.resolve("demo.run").count(), 1);
    i.replace_file("workspace.blood", listed);
    assert_eq!(i.build_units().len(), 2);
    assert_eq!(i.resolve("demo.run").count(), 2);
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
fn nested_workspaces_resolve_dependencies_and_batches_relative_to_their_root() {
    let workspace = "tools/ws/workspace.blood";
    let manifest =
        "#!/usr/bin/env blood\n/// Tool\n(. \x0bWorkspace\x0c{ members: [\"app\", \"lib\"] })";
    let main = "tools/ws/app/main.blood";
    let mut i = REGISTRY.test_index(&[
        ("workspace.blood", r#"Workspace { members: ["lib"] }"#),
        ("lib/package.blood", r#"Package { name: "lib" }"#),
        ("lib/api.blood", "namespace lib; fn run() {}"),
        (workspace, manifest),
        (
            "tools/ws/app/package.blood",
            r#"Package { name: "app" deps: [Dep { name: "lib" }] }"#,
        ),
        (main, "fn main() { lib.run() }"),
        (
            "tools/ws/lib/package.blood",
            r#"Package { name: "lib" batches: [Batch { include: ["lib/api.blood"] }] }"#,
        ),
        ("tools/ws/lib/api.blood", "namespace lib; fn run() {}"),
    ]);
    assert_eq!(i.imports(main), [vec!["tools/ws/lib/api.blood"]]);
    assert!(i.is_manifest(workspace));
    i.replace_file(workspace, r#"((.Workspace)) { members: ["app", "lib"] }"#);
    assert!(i.is_manifest(workspace));
    i.replace_file("tools/ws/app/package.blood",
        r#"((Package) { name: "app", deps: [(Dep) { name: "lib" }], unloaded: ["app/old.blood"] })"#);
    assert_eq!(i.classify_path("tools/ws/app/old.blood"), Role::Irrelevant);
    assert_eq!(i.imports(main), [vec!["tools/ws/lib/api.blood"]]);
    i.replace_file(workspace, "fn other() {}");
    assert!(!i.is_manifest(workspace));
    i.assert_external(i.file_imports(main).next().unwrap(), "lib.run");
    i.replace_file(workspace, manifest);
    assert_eq!(i.imports(main), [vec!["tools/ws/lib/api.blood"]]);
}

#[test]
fn literal_batch_exclusions_strip_only_one_trailing_slash() {
    let i = REGISTRY.test_index(&[
        (
            "package.blood",
            r#"Package { name: "app" batches: [
            Batch { name: "base", include: ["*.blood"], exclude: [".", "", "./", "./.", "old/", "keep//"] }
        ] }"#,
        ),
        ("main.blood", "pub fn run() {}"),
        ("old/main.blood", "pub fn old() {}"),
        ("keep/main.blood", "pub fn keep() {}"),
    ]);
    assert_eq!(i.role("main.blood"), Some(Role::Production));
    assert_eq!(i.role("old/main.blood"), Some(Role::Irrelevant));
    assert_eq!(i.role("keep/main.blood"), Some(Role::Production));
}

#[test]
fn standalone_selectors_strip_checkout_prefixes_once_and_omit_unloaded_parse_errors() {
    let manifest = r#"Package { name: "http"
        batches: [Batch { include: ["pkg/http/*.blood"] exclude: ["http/disabled.blood", "./http/inner.blood", "pkg//http/http.blood"] }]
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
    let mut dotted = ael_ast::SymbolIndex::for_checkout(
        std::path::Path::new("build..old/http"),
        &config,
        &REGISTRY,
    );
    dotted.insert(
        "package.blood",
        r#"Package { name: "http", batches: [
        Batch { include: ["*.blood"], exclude: ["http/disabled.blood"] }
    ] }"#,
    );
    assert_eq!(dotted.classify_path("disabled.blood"), Role::Production);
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

#[test]
fn unloaded_paths_override_batches_and_leave_the_symbol_index() {
    let package = r##"Package { name: r"app" src: r#"src"# batches: [Batch { name: "all" include: ["src/"] }] r#unloaded: ([(r"src/old/"), "src/\x76oid.\u{1FA78}"]) }"##;
    let mut i = REGISTRY.test_index(&[
        ("package.blood", package),
        ("src/draw.blood", "namespace app; fn draw() {}"),
        ("src/.draft.blood", "namespace app; fn draw() {}"),
        ("src/.scratch/live.blood", "namespace app; fn draw() {}"),
        ("src/old/draw.blood", "namespace app; fn draw() {}"),
        ("src/void.🩸", "namespace app; fn draw() {}"),
        ("extra.blood", "namespace app; fn draw() {}"),
        ("src/main.blood", "namespace app; fn run() { draw() }"),
    ]);
    assert_eq!(i.role("src/old/draw.blood"), Some(Role::Irrelevant));
    assert_eq!(i.role("src/void.🩸"), Some(Role::Irrelevant));
    assert_eq!(i.role("extra.blood"), Some(Role::Irrelevant));
    assert_eq!(i.resolve("app.draw").count(), 1);
    assert_eq!(i.imports("src/main.blood"), [vec!["src/draw.blood"]]);
    i.replace_file(
        "package.blood",
        &package.replace("src/old/", "src/draw.blood"),
    );
    assert_eq!(i.imports("src/main.blood"), [vec!["src/old/draw.blood"]]);
    i.replace_file("package.blood", r#"Package { name: "app" src: "src" }"#);
    assert_eq!(i.role("extra.blood"), Some(Role::Irrelevant));
}
