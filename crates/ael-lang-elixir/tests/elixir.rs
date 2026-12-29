use std::sync::LazyLock;

use ael_ast::Registry;
use ael_ast::model::{DeclKind, PinScheme, SymbolKind};
use ael_ast::resolve::Role;

static REGISTRY: LazyLock<Registry> =
    LazyLock::new(|| Registry::from_pack(ael_lang_elixir::register));

fn index() -> ael_ast::SymbolIndex {
    REGISTRY.new_index()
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
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module
                && s.module_path == "MyApp::Encoder::MyApp::User")
    );
    assert!(
        spans
            .iter()
            .any(|s| s.kind() == SymbolKind::Module && s.module_path == "MyApp::Encoder::MyApp::A")
    );
    let t_pub = spans.iter().find(|s| s.name == "t").unwrap();
    assert!(t_pub.is_public());
    assert_eq!(t_pub.as_decl().unwrap().kind, DeclKind::TypeAlias);
    assert!(
        !spans
            .iter()
            .find(|s| s.name == "internal")
            .unwrap()
            .is_public()
    );
    assert!(
        spans
            .iter()
            .find(|s| s.name == "token")
            .unwrap()
            .is_public()
    );

    // Every `for: [...]` target is registered as a provider, not just the first.
    idx.insert(
        "lib/consumer.ex",
        "defmodule Consumer do\n  alias MyApp.Encoder.MyApp.B\nend\n",
    );
    let b_import = idx.file_imports("lib/consumer.ex").next().unwrap();
    assert!(
        idx.resolve_import(b_import)
            .files
            .iter()
            .any(|f| f.file == "lib/my_app/encoder.ex")
    );
}

#[test]
fn multi_clause_deduplication_respects_arity_visibility_and_gaps() {
    let source = r#"
defmodule Math do
  def calc(0), do: Math.Helper.zero()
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
    assert_eq!(calcs.len(), 3, "expected 3 distinct calc spans: {calcs:#?}");
    let pub1 = calcs
        .iter()
        .find(|s| s.is_public() && s.start_line() == 3)
        .unwrap();
    assert_eq!(pub1.span.start_line(), 3);
    assert_eq!(pub1.span.end_line(), 3);
    let parts = &pub1.as_decl().unwrap().parts;
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].start_line(), 3);
    assert_eq!(parts[1].start_line(), 5);
    assert!(!pub1.intersects_lines(&[4].into_iter().collect()));
    assert!(pub1.intersects_lines(&[5].into_iter().collect()));
    assert_eq!(
        pub1.signature(),
        Some("def calc(0) | def calc(n) when n > 0")
    );

    let mut idx2 = index();
    idx2.insert("lib/math.ex", &source.replace("do: n", "do: n + 1"));
    let pub1_after = idx2
        .file("lib/math.ex")
        .iter()
        .find(|s| s.name == "calc" && s.is_public() && s.start_line() == 3)
        .unwrap();
    assert_ne!(pub1.body_hash(), pub1_after.body_hash());
    assert_eq!(pub1.signature(), pub1_after.signature());
    assert_eq!(
        pub1.signature_hash_for_scheme(PinScheme::Legacy),
        pub1_after.signature_hash_for_scheme(PinScheme::Legacy)
    );
    assert_eq!(
        pub1.signature_hash_for_scheme(PinScheme::Contract),
        pub1_after.signature_hash_for_scheme(PinScheme::Contract)
    );

    // Editing a later clause's guard or head pattern must update the merged signature and hash.
    let mut idx_guard = index();
    idx_guard.insert("lib/math.ex", &source.replace("when n > 0", "when n >= 0"));
    let pub1_guard = idx_guard
        .file("lib/math.ex")
        .iter()
        .find(|s| s.name == "calc" && s.is_public() && s.start_line() == 3)
        .unwrap();
    assert_eq!(
        pub1_guard.signature(),
        Some("def calc(0) | def calc(n) when n >= 0")
    );
    assert_ne!(
        pub1.signature_hash_for_scheme(PinScheme::Legacy),
        pub1_guard.signature_hash_for_scheme(PinScheme::Legacy)
    );
    assert_ne!(
        pub1.signature_hash_for_scheme(PinScheme::Contract),
        pub1_guard.signature_hash_for_scheme(PinScheme::Contract)
    );

    let mut idx_head = index();
    idx_head.insert(
        "lib/math.ex",
        &source.replace(
            "def calc(n) when n > 0, do: n",
            "def calc(m) when m > 0, do: m",
        ),
    );
    let pub1_head = idx_head
        .file("lib/math.ex")
        .iter()
        .find(|s| s.name == "calc" && s.is_public() && s.start_line() == 3)
        .unwrap();
    assert_eq!(
        pub1_head.signature(),
        Some("def calc(0) | def calc(m) when m > 0")
    );
    assert_ne!(
        pub1.signature_hash_for_scheme(PinScheme::Contract),
        pub1_head.signature_hash_for_scheme(PinScheme::Contract)
    );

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
    // `defdelegate run(x), to: Math.Worker` records the delegate target import.
    assert!(
        idx.file_imports("lib/math.ex")
            .any(|s| s.import_ref().unwrap().specifier == "Math.Worker")
    );
}

#[test]
fn lexical_aliases_imports_scoping_and_resolution() {
    let mut idx = index();
    idx.insert(
        "mix.exs",
        r#"
defmodule MyApp.MixProject do
  use Mix.Project
  @app :my_app

  def project do
    [
      app: @app,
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
    idx.insert(
        "apps/web/mix.exs",
        "defmodule Web.MixProject do\n  def project, do: [app: :web]\nend\n",
    );
    idx.insert("apps/web/lib/web.ex", "defmodule Web do\nend\n");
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
        "lib/my_app/service/helper.ex",
        "defmodule MyApp.Service.Helper do\nend\n",
    );
    idx.insert(
        "lib/my_app/behaviour.ex",
        "defmodule MyApp.Behaviour do\nend\n",
    );
    idx.insert(
        "lib/my_app/service.ex",
        r#"
defmodule MyApp.Service do
  @behaviour MyApp.Behaviour
  alias MyApp.Accounts.{User, Role}
  alias MyApp.Repo, as: DB
  import __MODULE__.Helper
  require Jason

  def run do
    DB.all(User)
    Elixir.Ecto.Repo.all()
    Jason.encode!(%{})
  end

  def scoped do
    alias MyApp.LocalOnly
    LocalOnly.ping()
  end

  def sibling do
    LocalOnly.ping()
  end

  defmodule Inner do
    def check, do: DB.ping()
  end
end
"#,
    );

    assert!(!idx.contains_file("mix.exs"));
    assert_eq!(idx.project_name().as_deref(), Some("my_app"));
    let units = idx.build_units();
    assert!(
        units
            .iter()
            .any(|u| u.kind == "mix" && u.name.as_deref() == Some("my_app") && u.complete)
    );
    assert!(
        units
            .iter()
            .any(|u| u.kind == "mix" && u.root == "apps/web" && u.name.as_deref() == Some("web"))
    );

    let imports: Vec<_> = idx.file_imports("lib/my_app/service.ex").collect();
    let resolves_to = |spec: &str, file: &str| {
        imports
            .iter()
            .filter(|s| s.import_ref().unwrap().specifier == spec)
            .any(|s| idx.resolve_import(s).files.iter().any(|f| f.file == file))
    };

    assert!(resolves_to("MyApp.Behaviour", "lib/my_app/behaviour.ex"));
    assert!(resolves_to(
        "MyApp.Accounts.User",
        "lib/my_app/accounts/user.ex"
    ));
    assert!(resolves_to(
        "MyApp.Accounts.Role",
        "lib/my_app/accounts/role.ex"
    ));
    assert!(resolves_to("MyApp.Repo", "lib/my_app/repo.ex"));
    assert!(resolves_to(
        "MyApp.Service.Helper",
        "lib/my_app/service/helper.ex"
    ));

    // Bare alias arg in `DB.all(User)` resolves through `alias MyApp.Accounts.{User, Role}`.
    assert!(imports.iter().any(
        |s| s.import_ref().unwrap().specifier == "MyApp.Accounts.User" && s.start_line() == 10
    ));
    // `Elixir.` prefix is stripped cleanly.
    assert!(
        imports
            .iter()
            .any(|s| s.import_ref().unwrap().specifier == "Ecto.Repo" && s.start_line() == 11)
    );
    // Function-local alias does not leak to sibling function.
    assert!(
        imports
            .iter()
            .any(|s| s.import_ref().unwrap().specifier == "LocalOnly" && s.start_line() == 21)
    );
    // Nested `defmodule` starts a fresh lexical scope (does not inherit outer `DB` alias).
    assert!(
        imports
            .iter()
            .any(|s| s.import_ref().unwrap().specifier == "DB" && s.start_line() == 25)
    );

    // Unresolved dep module links to Mix external package `jason`.
    let jason_hit = imports
        .iter()
        .filter(|s| s.import_ref().unwrap().specifier == "Jason")
        .any(|s| {
            idx.resolve_import(s)
                .external
                .iter()
                .any(|e| e.import.resolved_package() == Some("jason"))
        });
    assert!(jason_hit);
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
    let entries = idx.file_test_entries("test/my_app_test.exs");
    assert!(
        entries
            .iter()
            .any(|s| s.qualified == "math::adds numbers" && s.is_test())
    );
    assert!(
        !idx.file_verification_spans("test/my_app_test.exs")
            .iter()
            .any(|s| s.name.contains("dynamic"))
    );

    idx.insert("scripts/seed.exs", "alias MyApp.Repo\nRepo.insert()\n");
    let script_imports: Vec<_> = idx.file_imports("scripts/seed.exs").collect();
    assert_eq!(script_imports.len(), 2);
    assert!(
        script_imports
            .iter()
            .all(|s| s.import_ref().unwrap().specifier == "MyApp.Repo")
    );
}

#[test]
fn erased_type_annotations_do_not_emit_imports() {
    let mut idx = index();
    idx.insert(
        "lib/my_app/handler.ex",
        r#"
defmodule MyApp.Handler do
  @behaviour MyApp.Behaviour

  @type t :: TypeOnly.Input.t()
  @typep priv_t :: TypeOnly.Private.t()
  @opaque secret :: TypeOnly.Secret.t()

  @spec handle(SpecOnly.Arg.t()) :: SpecOnly.Ret.t()
  @spec constrained(a) :: SpecOnly.Out.t() when a: SpecOnly.Guard.t()
  @spec zero_arity :: SpecOnly.Zero.t()
  @callback on_event(CallbackOnly.Event.t()) :: {:ok, CallbackOnly.State.t()}
  @macrocallback expand(MacroCallbackOnly.Ast.t()) :: MacroCallbackOnly.Out.t()

  def handle(x) do
    RuntimeDep.process(x)
  end
end
"#,
    );

    let imports: Vec<&str> = idx
        .file_imports("lib/my_app/handler.ex")
        .map(|s| s.import_ref().unwrap().specifier.as_str())
        .collect();
    assert_eq!(imports, vec!["MyApp.Behaviour", "RuntimeDep"]);

    let type_aliases: Vec<&str> = idx
        .file("lib/my_app/handler.ex")
        .iter()
        .filter(|s| s.as_decl().is_some_and(|d| d.kind == DeclKind::TypeAlias))
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(type_aliases, vec!["t", "priv_t", "secret"]);
}
