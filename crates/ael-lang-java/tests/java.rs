use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use ael_ast::{DeclKind, EnabledLanguages, IndexConfig, Registry, RegistryBuilder, SymbolIndex};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_java::register(&mut b);
    b.build()
});

struct TestRepo(tempfile::TempDir);

impl TestRepo {
    fn non_git() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn path(&self, file: &str) -> PathBuf {
        self.root().join(file)
    }
    fn write(&self, file: &str, body: &str) -> &Self {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        self
    }
    fn remove(&self, file: &str) {
        fs::remove_file(self.path(file)).unwrap();
    }
}

fn java_config(ignore: &[String]) -> IndexConfig {
    IndexConfig::from_ignore_patterns_in(&REGISTRY, ignore)
        .with_languages(EnabledLanguages::bind_in(&REGISTRY, &["java".into()].into()).unwrap())
}

fn targets(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|s| index.resolve_import_targets(s))
        .collect()
}

fn provider_changes(
    repo: &TestRepo,
    config: &IndexConfig,
    caller: &str,
    changes: &[(&str, Option<&str>)],
) {
    let cold = || SymbolIndex::build_with_config(repo.root(), config);
    let mut index = cold();
    let routes = |i: &SymbolIndex| {
        i.file_imports(caller)
            .map(|s| i.resolve_import_outcome(s))
            .collect::<Vec<_>>()
    };
    for &(file, source) in changes {
        let before = index.clone();
        if let Some(src) = source {
            repo.write(file, src);
            if index.verification_files().any(|f| f == file) {
                index.replace_file(file, src);
            } else if config.ignore.is_ignored(file) {
                index.insert_verification_only(file, src);
            } else {
                index.insert(file, src);
            }
        } else {
            repo.remove(file);
            index.remove_file(file);
        }

        let fresh = cold();
        assert!(
            index
                .routing_affected(&before, &[file.into()])
                .contains(caller),
            "{file}"
        );
        assert_eq!(index.spans(), fresh.spans());
        assert_eq!(index.verification_spans(), fresh.verification_spans());
        assert_eq!(routes(&index), routes(&fresh));
    }
}

#[test]
fn java_declared_package_visibility_and_overloads() {
    let source = r#"package com.example.billing;
public sealed interface Bill permits Invoice {
    int total();
    @SuppressWarnings("internal use") private void helper() {}
    @interface Rate { int value(); }
    enum Status { READY }
    record Price(int cents) { public Price { check(); } }
}
final class Invoice implements Bill { public int total() { return 0; } }
public class Service {
    public Service() {}
    public static final int LOW = 1, HIGH = 2;
    static int mutable;
    protected void hook() {}
    public void calculate(int i) { class Local {} }
    public void calculate(String s) {}
    Runnable task = new Runnable() { public void run() {} };
}"#;
    let repo = TestRepo::non_git();
    repo.write("Other.java", source);
    let index = SymbolIndex::build_with_config(repo.root(), &java_config(&[]));
    use DeclKind::*;
    let mut declarations = index
        .file("Other.java")
        .iter()
        .filter(|s| s.as_decl().is_some());
    for (kind, public, restricted, names) in [
        (Interface, true, false, "Bill"),
        (Method, true, false, "Bill::total"),
        (Method, false, false, "Bill::helper"),
        (Interface, true, false, "Bill::Rate"),
        (Method, true, false, "Bill::Rate::value"),
        (Enum, true, false, "Bill::Status"),
        (Class, true, false, "Bill::Price"),
        (Method, true, false, "Bill::Price::Price"),
        (Class, false, true, "Invoice"),
        (Method, false, true, "Invoice::total"),
        (Class, true, false, "Service"),
        (Method, true, false, "Service::Service"),
        (Const, true, false, "Service::LOW Service::HIGH"),
        (Method, false, true, "Service::hook"),
        (Method, true, false, "Service::calculate Service::calculate"),
    ] {
        for name in names.split_whitespace() {
            let s = declarations.next().unwrap();
            assert_eq!(s.qualified, name);
            assert_eq!(s.as_decl().unwrap().kind, kind);
            assert_eq!((s.is_public(), s.is_restricted()), (public, restricted));
        }
    }
    assert!(declarations.next().is_none());
    let methods: Vec<_> = index
        .resolve("com.example.billing.Service.calculate")
        .collect();
    assert_eq!(methods.len(), 2);
    assert_ne!(methods[0].signature(), methods[1].signature());
    assert_eq!(methods[0].module_path, "com::example::billing");
    let bill = index.resolve("Bill").next().unwrap();
    assert!(bill.signature().unwrap().contains("permits Invoice"));
}

#[test]
fn java_signatures_and_constructor_scope() {
    let path = Path::new("Service.java");
    let source = r#"public class Service {
 Service() { init(); // @ael-label setup
 finish(); }
 /** @ael-label route */
 @GetMapping("/items")
 public static <T> T get(T key) throws Failure {return key;}
 String s="""
 // @ael-label fake
 """;
}"#;
    let signature = |src: &str| {
        let syms = REGISTRY.extract_symbols(path, src);
        let method = syms.iter().find(|s| s.qualified == "Service::get").unwrap();
        method.signature().unwrap().to_owned()
    };
    let original = signature(source);
    let body = source.replace("return key", "return null");
    assert_eq!(original, signature(&body));
    assert_eq!(original, signature(&source.replace("T key", "\n  T key\n")));
    for (from, to) in [
        ("/items", "/all"),
        ("static", "final"),
        ("<T>", "<T extends Number>"),
        ("T get", "Object get"),
        ("T key", "int key"),
        ("Failure", "Exception"),
    ] {
        assert_ne!(original, signature(&source.replace(from, to)));
    }
    let labels = REGISTRY.extract_labels(path, source);
    assert_eq!(labels.len(), 2);
    let changed = REGISTRY.extract_labels(path, &body);
    assert_eq!(labels[0].scope_hash, changed[0].scope_hash);
    assert_ne!(labels[1].scope_hash, changed[1].scope_hash);
    assert_ne!(
        labels[0].scope_hash,
        REGISTRY.extract_labels(path, &source.replace("init()", "reset()"))[0].scope_hash
    );
}

#[test]
fn java_imports_follow_declared_types_across_modules() {
    const APP: &str = "web/src/main/java/Controller.java";
    const STORE: &str = "core/src/main/java/Storage.java";
    const SOURCE: &str = "package com.acme; public class Store { public static class Item {} public static void open() {} }";
    let repo = TestRepo::non_git();
    repo.write("core/pom.xml", "<project/>")
        .write("web/build.gradle.kts", "")
        .write(
            APP,
            r#"package web;
import com.acme.Store;
import com.acme.Store.Item;
import static com.acme.Store.open;
import static com.acme.Store.*;
import com.acme.*;
import org.springframework.stereotype.Controller;
@Controller class Orders {}"#,
        )
        .write(STORE, SOURCE)
        .write("extra.java", "package com.acme; class Extra {}")
        .write(
            "internal.java",
            "package com.acme.internal; class Helper {}",
        )
        .write("core/src/test/java/Store.java", SOURCE);
    let index = SymbolIndex::build_with_config(repo.root(), &java_config(&[]));
    let files = targets(&index, APP);
    assert_eq!(files.len(), 6);
    assert!(files[..4].iter().all(|v| v == &[STORE]));
    assert_eq!(files[4], [STORE, "extra.java"]);
    let span = index.file_imports(APP).nth(5).unwrap();
    let external = index.resolve_import(span).external;
    assert_eq!(
        external[0].import.specifier(),
        "org.springframework.stereotype.Controller"
    );
    let named = index.file_named_imports(APP);
    let names = named.iter().map(|n| n.symbol.as_str());
    assert!(names.eq(["Store", "Item", "open", "Controller"]));
    let member = named[2].span;
    assert!(member.import_mentions("open").precise);
    assert!(!member.import_mentions("close").matches);
}

#[test]
fn java_provider_changes_match_a_cold_index_and_affect_unchanged_callers() {
    const APP: &str = "web/App.java";
    const STORE: &str = "lib/Store.java";
    const IGNORED: &str = "ignored/Store.java";
    const SOURCE: &str = "package data; public class Store { public static class Item {} }";
    const MOVED: &str = "package moved; class Store {}";
    let repo = TestRepo::non_git();
    repo.write(
        APP,
        "import data.Store; import data.Store.Item; import data.*; class App {}",
    )
    .write(STORE, SOURCE);
    let config = java_config(&["ignored/**".into()]);
    provider_changes(
        &repo,
        &config,
        APP,
        &[
            (IGNORED, Some(SOURCE)),
            (IGNORED, Some(MOVED)),
            (IGNORED, Some(SOURCE)),
            (IGNORED, None),
            ("other.java", Some(SOURCE)),
            (STORE, Some(MOVED)),
            ("other.java", None),
            (STORE, Some(SOURCE)),
            (STORE, Some("package data; class Renamed {}")),
            (STORE, Some(SOURCE)),
            (STORE, None),
            (STORE, Some(SOURCE)),
        ],
    );
}

#[test]
fn explicit_imports_can_target_package_local_types() {
    let repo = TestRepo::non_git();
    repo.write(
        "app/Client.java",
        "package app; import app.Local; class Client {}",
    )
    .write("lib/Local.java", "package app; class Local {}");
    assert!(
        !SymbolIndex::build_with_config(repo.root(), &IndexConfig::new(&REGISTRY)).has_source()
    );
    let index = SymbolIndex::build_with_config(repo.root(), &java_config(&[]));
    let import = index.file_imports("app/Client.java").next().unwrap();
    assert_eq!(index.resolve_import_targets(import), ["lib/Local.java"]);
}

#[test]
fn java_providers() {
    let mut i = SymbolIndex::new(&REGISTRY);
    i.insert(
        "A.java",
        "package p; public class A { public A(){} public class Inner {} static void run(){} } class B {static void run(){}}",
    );
    i.insert("B.java", "package p.A; class B {} class C {}");
    i.insert("src/test/Mock.java", "package p; class A {}");
    let app = "App.java";
    i.insert(
        app,
        "import p.A; import p.A.Inner; import static p.A.run; import p.A.*;",
    );
    let mut imports = i.file_imports(app);
    for name in ["A", "A::Inner", "A::run"] {
        let r = i.resolve_import(imports.next().unwrap());
        assert_eq!(r.names["A.java"], [name.to_owned()].into());
    }
    assert!(i.resolve_import(imports.next().unwrap()).names.is_empty());
    assert_eq!(targets(&i, app)[3], ["A.java", "B.java"]);
    drop(imports);
    i.replace_file("A.java", "package p; class Other {}");
    assert_eq!(targets(&i, app)[3], ["B.java"]);
}
