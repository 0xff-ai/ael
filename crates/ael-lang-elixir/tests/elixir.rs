use ael_ast::core::RegistryBuilder;
use ael_ast::model::{DeclKind, SymbolKind};
use ael_ast::resolve::Role;

fn index() -> ael_ast::SymbolIndex {
    let mut b = RegistryBuilder::new();
    ael_lang_elixir::register(&mut b);
    let registry = Box::leak(Box::new(b.build()));
    registry.new_index()
}

#[test]
fn modules_protocols_impls_and_nested_qualification() {
    let mut idx = index();
    idx.insert(
        "lib/my_app/encoder.ex",
        r#"
defprotocol MyApp.Encoder do
  @type t :: term()
  def encode(value)
end

defmodule Elixir.MyApp.User do
  defmodule Profile do
    @typep internal :: map()
    @opaque token :: binary()
    def name(u), do: u.name
  end

  defimpl MyApp.Encoder do
    def encode(user), do: user.id
  end
end

defimpl MyApp.Encoder, for: [MyApp.A, MyApp.B] do
  def encode(v), do: v
end
"#,
    );
    let spans = idx.file("lib/my_app/encoder.ex");
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Trait && s.canonical_name() == "MyApp::Encoder")
    );
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module && s.module_path == "MyApp::User")
    );
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module && s.module_path == "MyApp::User::Profile")
    );
    // defimpl with omitted `for:` targets enclosing MyApp.User
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module
                && s.module_path == "MyApp::Encoder::MyApp::User")
    );
    // defimpl with list `for:`
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module && s.module_path == "MyApp::Encoder::MyApp::A")
    );
    let t_pub = spans.iter().find(|s| s.name == "t").unwrap();
    assert!(t_pub.is_public());
    assert_eq!(t_pub.as_decl().unwrap().kind, DeclKind::TypeAlias);
    let t_priv = spans.iter().find(|s| s.name == "internal").unwrap();
    assert!(!t_priv.is_public());
    let t_opaque = spans.iter().find(|s| s.name == "token").unwrap();
    assert!(t_opaque.is_public());
}

#[test]
fn multi_clause_deduplication_respects_arity_visibility_and_gaps() {
    let source = r#"
defmodule Math do
  def calc(0), do: :zero
  def helper, do: :ok
  def calc(n) when n > 0, do: n

  def calc(a, b), do: a + b
  defp calc(x), do: -x

  defmacro my_macro(x), do: x
  defmacrop priv_macro(x), do: x
  defguard is_even(x) when rem(x, 2) == 0
  defguardp is_priv(x) when x == 1
  defdelegate run(x), to: Math.Worker
end
"#;
    let mut idx = index();
    idx.insert("lib/math.ex", source);
    let spans = idx.file("lib/math.ex");
    let calcs: Vec<_> = spans
        .iter()
        .filter(|s| s.name == "calc" && s.kind() == SymbolKind::Function)
        .collect();
    // 1. public calc/1 (merged across lines 3 and 5)
    // 2. public calc/2 (line 7)
    // 3. private calc/1 (line 8)
    assert_eq!(calcs.len(), 3, "expected 3 distinct calc spans: {calcs:#?}");
    let pub1 = calcs
        .iter()
        .find(|s| s.is_public() && s.start_line() == 3)
        .unwrap();
    // Must NOT widen span across `helper` on line 4.
    assert_eq!(pub1.span.start_line(), 3);
    assert_eq!(pub1.span.end_line(), 3);
    let parts = &pub1.as_decl().unwrap().parts;
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].start_line(), 3);
    assert_eq!(parts[1].start_line(), 5);
    assert!(!pub1.intersects_lines(&[4].into_iter().collect()));
    assert!(pub1.intersects_lines(&[5].into_iter().collect()));

    // Changing second clause changes the merged symbol's body_hash.
    let mut idx2 = index();
    idx2.insert("lib/math.ex", &source.replace("do: n", "do: n + 1"));
    let pub1_after = idx2
        .file("lib/math.ex")
        .iter()
        .find(|s| s.name == "calc" && s.is_public() && s.start_line() == 3)
        .unwrap();
    assert_ne!(pub1.body_hash(), pub1_after.body_hash());

    // Visibility checks for macro/guard/delegate forms.
    for (name, expected_pub) in [
        ("my_macro", true),
        ("priv_macro", false),
        ("is_even", true),
        ("is_priv", false),
        ("run", true),
    ] {
        let s = spans.iter().find(|s| s.name == name).unwrap();
        assert_eq!(s.is_public(), expected_pub, "{name}");
    }
}

#[test]
fn lexical_aliases_imports_scoping_and_resolution() {
    let mut idx = index();
    idx.insert(
        "mix.exs",
        r#"
defmodule MyApp.MixProject do
  use Mix.Project

  def project do
    [
      app: :my_app,
      version: "0.1.0",
      deps: deps()
    ]
  end

  defp deps do
    [
      {:jason, "~> 1.4"}
    ]
  end
end
"#,
    );
    idx.insert("lib/my_app/repo.ex", "defmodule MyApp.Repo do\nend\n");
    idx.insert(
        "lib/my_app/accounts/user.ex",
        "defmodule MyApp.Accounts.User do\n  def fetch, do: :ok\nend\n",
    );
    idx.insert(
        "lib/my_app/accounts/role.ex",
        "defmodule MyApp.Accounts.Role do\nend\n",
    );
    idx.insert(
        "lib/my_app/service.ex",
        r#"
defmodule MyApp.Service do
  alias MyApp.Accounts.{User, Role}
  alias MyApp.Repo, as: DB
  import __MODULE__.Helper
  require Jason

  def run do
    User.fetch()
    DB.all()
    Jason.encode!(%{})
  end

  def scoped do
    alias MyApp.LocalOnly
    LocalOnly.ping()
  end

  def sibling do
    LocalOnly.ping()
  end
end
"#,
    );
    idx.insert(
        "lib/my_app/service/helper.ex",
        "defmodule MyApp.Service.Helper do\nend\n",
    );

    // mix.exs is a manifest, not a source module, and supplies project name + build unit.
    assert!(!idx.contains_file("mix.exs"));
    assert_eq!(idx.project_name().as_deref(), Some("my_app"));
    let units = idx.build_units();
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].kind, "mix");
    assert_eq!(units[0].name.as_deref(), Some("my_app"));
    assert!(units[0].complete);

    let imports: Vec<_> = idx.file_imports("lib/my_app/service.ex").collect();
    let resolve_targets = |spec: &str| {
        imports
            .iter()
            .filter(|s| s.import_ref().unwrap().specifier == spec)
            .map(|s| idx.resolve_import(s))
            .collect::<Vec<_>>()
    };

    let user_res = resolve_targets("MyApp.Accounts.User");
    assert!(user_res.iter().any(|r| {
        r.files
            .iter()
            .any(|f| f.file == "lib/my_app/accounts/user.ex")
    }));
    let role_res = resolve_targets("MyApp.Accounts.Role");
    assert!(role_res.iter().any(|r| {
        r.files
            .iter()
            .any(|f| f.file == "lib/my_app/accounts/role.ex")
    }));
    let repo_res = resolve_targets("MyApp.Repo");
    assert!(
        repo_res
            .iter()
            .any(|r| r.files.iter().any(|f| f.file == "lib/my_app/repo.ex"))
    );
    let helper_res = resolve_targets("MyApp.Service.Helper");
    assert!(helper_res.iter().any(|r| {
        r.files
            .iter()
            .any(|f| f.file == "lib/my_app/service/helper.ex")
    }));

    // Function-local alias resolves inside `scoped` but must NOT leak into `sibling`.
    assert!(
        imports
            .iter()
            .any(|s| s.import_ref().unwrap().specifier == "MyApp.LocalOnly")
    );
    assert!(
        imports
            .iter()
            .any(|s| s.import_ref().unwrap().specifier == "LocalOnly" && s.start_line() == 20)
    );

    // Unresolved dep module links to Mix external package `jason`.
    let jason_res = resolve_targets("Jason");
    assert!(jason_res.iter().any(|r| {
        r.external
            .iter()
            .any(|e| e.import.resolved_package() == Some("jason"))
    }));
}

#[test]
fn exunit_tests_top_level_scripts_classification_and_ignores() {
    let mut idx = index();
    assert_eq!(idx.classify_path("lib/foo.ex"), Role::Production);
    assert_eq!(idx.classify_path("test/foo_test.exs"), Role::Test);
    assert_eq!(idx.classify_path("test/test_helper.exs"), Role::Test);
    assert_eq!(idx.classify_path("test/support/data_case.ex"), Role::Test);
    assert_eq!(idx.classify_path("mix.exs"), Role::Irrelevant);
    assert_eq!(idx.classify_path("config/runtime.exs"), Role::Irrelevant);

    assert_eq!(
        idx.suggested_ignore("_build/dev/lib/foo.ex"),
        Some("_build/**".into())
    );
    assert_eq!(
        idx.suggested_ignore("deps/jason/lib/jason.ex"),
        Some("deps/**".into())
    );
    assert_eq!(
        idx.suggested_ignore("apps/web/.elixir_ls/build.ex"),
        Some("apps/web/.elixir_ls/**".into())
    );

    idx.insert_test(
        "test/my_app_test.exs",
        r#"
defmodule MyAppTest do
  use ExUnit.Case

  describe "math" do
    test "adds numbers" do
      assert 1 + 1 == 2
    end

    test "handles #{:dynamic}" do
      assert true
    end
  end
end
"#,
    );
    let tests = idx.file_verification_spans("test/my_app_test.exs");
    assert!(
        tests
            .iter()
            .any(|s| s.qualified == "math::adds numbers" && s.is_test())
    );
    assert!(!tests.iter().any(|s| s.name.contains("dynamic")));

    // Top-level .exs script directives still extract cleanly.
    idx.insert("scripts/seed.exs", "alias MyApp.Repo\nRepo.insert()\n");
    let script_imports: Vec<_> = idx.file_imports("scripts/seed.exs").collect();
    assert_eq!(script_imports.len(), 2);
    assert!(
        script_imports
            .iter()
            .all(|s| s.import_ref().unwrap().specifier == "MyApp.Repo")
    );
}
