import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Verification core"
    statement = "Combines the shared semantic model, workspace compiler and source index behind a repository session."
}

ael.Component("ael_model") {
    title = "AEL Model"
    statement = "Defines typed entities, graph relations, diagnostics and the report types shared across runtimes."
    parent = ref.Component("core")
    satisfies = [ref.Requirement("deterministic_verification"), ref.Requirement("portable_compilation")]
    forbids = [
        ref.Component("ael_kcl", per = ref.Decision("layered_workspace"))
        ref.Component("ael_ast", per = ref.Decision("layered_workspace"))
        ref.Component("ael_langs", per = ref.Decision("layered_workspace"))
        ref.Component("ael_engine", per = ref.Decision("layered_workspace"))
        ref.Component("ael_cli", per = ref.Decision("layered_workspace"))
        ref.Extern("gix", per = ref.Decision("layered_workspace"))
        ref.Extern("kcl_runner", per = ref.Decision("layered_workspace"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-model/**")]}]
}

ael.Component("ael_ast") {
    title = "Grammar-free AST core"
    statement = "Defines Language and ProjectModel traits, Tree-sitter query builders, source sets and the neutral SymbolIndex without concrete language grammars or manifest parsers."
    parent = ref.Component("core")
    preserves = [ref.Invariant("language_pack_isolation")]
    uses = [
        ref.Extern("tree_sitter")
    ]
    forbids = [
        ref.Component("ael_langs", per = ref.Decision("isolated_language_packs"))
        ref.Component("ael_model", per = ref.Decision("neutral_index"))
        ref.Component("ael_kcl", per = ref.Decision("neutral_index"))
        ref.Component("ael_engine", per = ref.Decision("neutral_index"))
        ref.Component("ael_cli", per = ref.Decision("layered_workspace"))
        ref.Extern("gix", per = ref.Decision("neutral_index"))
        ref.Extern("kcl_runner", per = ref.Decision("neutral_index"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-ast/**")]}]
}

ael.Component("ael_langs") {
    title = "Built-in language catalog"
    statement = "Registers enabled built-in language packs into an ael-ast Registry without re-exporting core AST types."
    parent = ref.Component("core")
    preserves = [ref.Invariant("language_pack_isolation")]
    uses = [
        ref.Component("ael_ast")
        ref.Component("ael_lang_c")
        ref.Component("ael_lang_csharp")
        ref.Component("ael_lang_gdscript")
        ref.Component("ael_lang_cuda")
        ref.Component("ael_lang_elixir")
        ref.Component("ael_lang_go")
        ref.Component("ael_lang_java")
        ref.Component("ael_lang_luau")
        ref.Component("ael_lang_python")
        ref.Component("ael_lang_rust")
        ref.Component("ael_lang_solidity")
        ref.Component("ael_lang_typescript")
    ]
    forbids = [
        ref.Component("ael_model", per = ref.Decision("neutral_index"))
        ref.Component("ael_kcl", per = ref.Decision("neutral_index"))
        ref.Component("ael_engine", per = ref.Decision("neutral_index"))
        ref.Component("ael_cli", per = ref.Decision("layered_workspace"))
        ref.Extern("gix", per = ref.Decision("neutral_index"))
        ref.Extern("kcl_runner", per = ref.Decision("neutral_index"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-langs/**")]}]
}

_lang_packs = [
    ref.Component("ael_lang_c")
    ref.Component("ael_lang_cuda")
    ref.Component("ael_lang_csharp")
    ref.Component("ael_lang_elixir")
    ref.Component("ael_lang_gdscript")
    ref.Component("ael_lang_go")
    ref.Component("ael_lang_java")
    ref.Component("ael_lang_luau")
    ref.Component("ael_lang_python")
    ref.Component("ael_lang_rust")
    ref.Component("ael_lang_solidity")
    ref.Component("ael_lang_typescript")
]

_forbid_others = lambda pack: ael.ComponentRef, extras: [ael.ComponentRef] = [] -> [ael.ComponentRef] {
    [
        ref.Component(other.id, per = ref.Decision("isolated_language_packs"))
        for other in extras + _lang_packs
        if other.id != pack.id
    ]
}

ael.Component("ael_project_npm") {
    title = "Shared npm project model"
    statement = "Discovers and parses package.json, pnpm-workspace.yaml and tsconfig.json manifests for npm-ecosystem language packs."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast")]
    forbids = _forbid_others(ref.Component("ael_project_npm")) + [
        ref.Extern("tree_sitter", per = ref.Decision("isolated_language_packs"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-project-npm/**")]}]
}

ael.Component("ael_lang_c") {
    title = "C language pack"
    statement = "Extracts C and header declarations and preprocessor include edges."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_c"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-c/**")]}]
}

ael.Component("ael_lang_csharp") {
    title = "C# language pack"
    statement = "Extracts C# namespaces, types, members and using directives and resolves namespace targets."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_csharp"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-csharp/**")]}]
}

ael.Component("ael_lang_gdscript") {
    title = "GDScript language pack"
    statement = "Extracts GDScript classes, signals, methods and resource preloads and resolves Godot paths."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_gdscript"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-gdscript/**")]}]
}

ael.Component("ael_lang_cuda") {
    title = "CUDA language pack"
    statement = "Extracts explicit device and global CUDA functions."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_cuda"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-cuda/**")]}]
}

ael.Component("ael_lang_elixir") {
    title = "Elixir language pack"
    statement = "Extracts Elixir modules, protocols, implementations, functions, types and ExUnit anchors and resolves lexical scopes and mix.exs projects."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_elixir"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-elixir/**")]}]
}

ael.Component("ael_lang_go") {
    title = "Go language pack"
    statement = "Extracts Go packages, types, methods and imports and resolves go.mod and go.work modules."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_go"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-go/**")]}]
}

ael.Component("ael_lang_java") {
    title = "Java language pack"
    statement = "Extracts Java packages, types, members and imports and resolves declared package providers across modules."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_java"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-java/**")]}]
}

ael.Component("ael_lang_luau") {
    title = "Luau language pack"
    statement = "Extracts Luau bindings, exported types, functions and require calls and resolves module paths."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_luau"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-luau/**")]}]
}

ael.Component("ael_lang_python") {
    title = "Python language pack"
    statement = "Extracts Python classes, functions, typing guards and imports and resolves pyproject.toml and source roots."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_python"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-python/**")]}]
}

ael.Component("ael_lang_rust") {
    title = "Rust language pack"
    statement = "Extracts Rust declarations, trait contracts and path references and resolves Cargo workspace and crate dependencies."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_rust"), [ref.Component("ael_project_npm")])
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-rust/**")]}]
}

ael.Component("ael_lang_solidity") {
    title = "Solidity language pack"
    statement = "Extracts Solidity contracts, interfaces, libraries and imports and resolves Foundry remappings and npm packages."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Component("ael_project_npm"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_solidity"))
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-solidity/**")]}]
}

ael.Component("ael_lang_typescript") {
    title = "TypeScript language pack"
    statement = "Extracts TypeScript and JavaScript declarations, test blocks and module bindings and resolves barrels and OXC workspace paths."
    parent = ref.Component("ael_langs")
    uses = [ref.Component("ael_ast"), ref.Component("ael_project_npm"), ref.Extern("tree_sitter")]
    forbids = _forbid_others(ref.Component("ael_lang_typescript"))
    binds = [impl.Bind {code = [impl.Glob("crates/ael-lang-typescript/**")]}]
}

ael.Component("ael_kcl") {
    title = "Workspace compiler"
    statement = "Discovers authored packages, supplies built-in schemas and lowers KCL declarations into a typed workspace."
    parent = ref.Component("core")
    implements = [ref.Interface("workspace_format")]
    satisfies = [ref.Requirement("portable_compilation")]
    uses = [
        ref.Component("ael_model")
        ref.Extern("kcl_runner")
    ]
    forbids = [
        ref.Component("ael_engine", per = ref.Decision("portable_projection"))
        ref.Component("ael_ast", per = ref.Decision("portable_projection"))
        ref.Component("ael_langs", per = ref.Decision("portable_projection"))
        ref.Extern("gix", per = ref.Decision("portable_projection"))
        ref.Extern("tree_sitter", per = ref.Decision("portable_projection"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-kcl/**")]}]
}

ael.Component("ael_engine") {
    title = "AEL Engine"
    statement = "Joins a workspace graph with source and Git evidence to answer queries, evaluate changes and record pins."
    parent = ref.Component("core")
    implements = [ref.Interface("engine_api")]
    uses = [
        ref.Component("ael_model")
        ref.Component("ael_kcl")
        ref.Component("ael_ast")
        ref.Component("ael_langs")
        ref.Extern("gix")
        ref.Component("ael_testkit", purpose = "Builds isolated middleware repositories in contract tests only.")
    ]
    forbids = [
        ref.Component("ael_cli", per = ref.Decision("layered_workspace"))
    ] + [
        ref.Component(pack.id, reason = "Language packs are reached through ael_langs.")
        for pack in _lang_packs + [ref.Component("ael_project_npm")]
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-engine/**")]}]
}

ael.Component("cli_and_dist") {
    title = "CLI and distribution"
    statement = "Delivers the native command, agent integrations and release packages to developers and automation."
    forbids = [ref.Component("ael_langs", reason = "Only ael_engine works with language packs.")]
}

ael.Component("ael_cli") {
    title = "Command line and daemon"
    statement = "Runs commands and hooks, installs integrations and serves worktree sessions over local control and Workbench transports."
    parent = ref.Component("cli_and_dist")
    implements = [ref.Interface("command_line"), ref.Interface("local_control"), ref.Interface("workbench_reports")]
    uses = [
        ref.Component("ael_engine")
        ref.Component("ael_model")
        ref.Interface("engine_api")
    ]
    forbids = [
        ref.Component("ael_ast", per = ref.Decision("layered_workspace"))
        ref.Component("ael_langs", per = ref.Decision("layered_workspace"))
        ref.Component("ael_kcl", per = ref.Decision("layered_workspace"))
        ref.Extern("gix", per = ref.Decision("layered_workspace"))
        ref.Extern("tree_sitter", per = ref.Decision("layered_workspace"))
        ref.Extern("kcl_runner", per = ref.Decision("layered_workspace"))
        ref.Component("workbench", per = ref.Decision("layered_workspace"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-cli/**")]}]
}

ael.Component("ael_wasm") {
    title = "WASI compiler"
    statement = "Projects a spec into a Workbench bundle in environments without native indexing and Git support."
    implements = [ref.Interface("workbench_reports")]
    satisfies = [ref.Requirement("portable_compilation")]
    preserves = [ref.Invariant("static_evidence")]
    uses = [
        ref.Component("ael_kcl")
        ref.Component("ael_model")
    ]
    forbids = [
        ref.Component("ael_engine", per = ref.Decision("portable_projection"))
        ref.Component("ael_ast", per = ref.Decision("portable_projection"))
        ref.Component("ael_langs", per = ref.Decision("portable_projection"))
        ref.Extern("gix", per = ref.Decision("portable_projection"))
        ref.Extern("tree_sitter", per = ref.Decision("portable_projection"))
    ]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-wasm/**")]}]
}

ael.Component("ael_testkit") {
    title = "Rust test support"
    statement = "Provides isolated repositories and reusable middleware for exercising real workspaces in Rust tests."
    uses = [ref.Extern("gix")]
    forbids = [ref.Component("ael_langs", reason = "Only ael_engine works with language packs.")]
    binds = [impl.Bind {code = [impl.Glob("crates/ael-testkit/src/**")]}]
}

ael.Component("workbench") {
    title = "AEL Workbench"
    statement = "Coordinates navigation, workspace selection, perspectives and overlays for people exploring a specification."
    satisfies = [ref.Requirement("explore_workspace")]
    preserves = [ref.Invariant("selection_survives_navigation")]
    forbids = [
        ref.Component("core", per = ref.Decision("browser_report_boundary"))
        ref.Component("ael_cli", per = ref.Decision("browser_report_boundary"))
        ref.Extern("gix", per = ref.Decision("browser_report_boundary"))
        ref.Extern("tree_sitter", per = ref.Decision("browser_report_boundary"))
        ref.Extern("kcl_runner", per = ref.Decision("browser_report_boundary"))
        ref.Extern("node_fs", per = ref.Decision("browser_report_boundary"))
        ref.Extern("node_processes", per = ref.Decision("browser_report_boundary"))
    ]
    uses = [
        ref.Component("workspace_data")
        ref.Component("reader")
        ref.Component("atlas")
        ref.Component("diagrams")
        ref.Component("presentation")
        ref.Component("theme")
    ]
    binds = [
        impl.Bind {
            code = [impl.Glob("ui/src/*.ts"), impl.Glob("ui/src/*.tsx"), impl.Glob("ui/src/app/**"), impl.Glob("ui/src/chrome/**")]
        }
    ]
}

ael.Component("workspace_data") {
    title = "Workbench data access"
    statement = "Translates live responses, static snapshots and browser compilation into a common graph and query model."
    parent = ref.Component("workbench")
    uses = [
        ref.Component("theme")
        ref.Interface("workbench_reports")
    ]
    binds = [impl.Bind {code = [impl.Glob("ui/src/ael/**")]}]
}

ael.Component("reader") {
    title = "Reading and review"
    statement = "Renders specification documents, edit contracts, provenance and diagnostics with links to the underlying evidence."
    parent = ref.Component("workbench")
    uses = [
        ref.Component("workspace_data")
        ref.Component("presentation")
        ref.Component("diagrams")
        ref.Component("theme")
    ]
    binds = [
        impl.Bind {
            code = [impl.Glob("ui/src/document/**"), impl.Glob("ui/src/reading/**"), impl.Glob("ui/src/review/**")]
        }
    ]
}

ael.Component("atlas") {
    title = "Architecture atlas"
    statement = "Projects components, relationships and flows onto a navigable map with expandable scopes and highlights."
    parent = ref.Component("workbench")
    uses = [
        ref.Component("workspace_data")
        ref.Component("diagrams")
        ref.Component("presentation")
    ]
    binds = [impl.Bind {code = [impl.Glob("ui/src/atlas/**")]}]
}

ael.Component("diagrams") {
    title = "Relationship diagrams"
    statement = "Lays out flow steps, dependency boundaries and the effects of graph changes for Workbench views."
    parent = ref.Component("workbench")
    uses = [
        ref.Component("workspace_data")
        ref.Component("presentation")
        ref.Component("ui_tooling", purpose = "Enumerates captured workspace graphs in layout tests.")
    ]
    binds = [impl.Bind {code = [impl.Glob("ui/src/diagrams/**")]}]
}

ael.Component("presentation") {
    title = "Shared presentation"
    statement = "Renders shared domain values, file links and controls across Workbench views."
    parent = ref.Component("workbench")
    uses = [
        ref.Component("workspace_data")
        ref.Component("theme")
    ]
    binds = [impl.Bind {code = [impl.Glob("ui/src/atoms/**")]}]
}

ael.Component("ui_tooling") {
    title = "Workbench tooling"
    statement = "Builds and exports the Workbench, generates schema bindings and captures live test data."
    uses = [
        ref.Extern("node_fs")
        ref.Extern("node_processes")
        ref.Component("workspace_data")
    ]
    forbids = [ref.Component("ael_langs", reason = "Only ael_engine works with language packs.")]
    binds = [
        impl.Bind {
            code = [impl.Glob("ui/*.ts"), impl.Glob("ui/scripts/**"), impl.Glob("ui/src/testing/**")]
        }
    ]
}

ael.Component("delivery") {
    title = "Release and CI tooling"
    statement = "Runs repository gates, coordinates releases and stages platform packages for distribution."
    parent = ref.Component("cli_and_dist")
    satisfies = [ref.Requirement("review_authority")]
    uses = [ref.Extern("node_fs")]
    binds = [impl.Bind {code = [impl.Glob("scripts/**"), impl.Glob("npm/scripts/**")]}]
}

ael.Component("npm_launcher") {
    title = "Platform launcher"
    statement = "Locates the packaged executable for the current platform and passes through command arguments."
    parent = ref.Component("cli_and_dist")
    uses = [ref.Extern("node_processes"), ref.Interface("command_line")]
    binds = [impl.Bind {code = [impl.Glob("npm/ael/**")]}]
}

ael.Component("pi_extension") {
    title = "Pi integration"
    statement = "Connects Pi session events to the AEL command line for repository guidance and verification."
    parent = ref.Component("cli_and_dist")
    uses = [ref.Interface("command_line")]
    binds = [impl.Bind {code = [impl.Glob("npm/pi-ael/**")]}]
}

ael.Component("theme") {
    title = "Display preferences"
    statement = "Adapts the Workbench to the selected theme, viewport and device preferences."
    parent = ref.Component("workbench")
    binds = [impl.Bind {code = [impl.Glob("ui/src/theme/**")]}]
}

ael.Extern("gix") {
    title = "Git object access"
    statement = "Resolves repository revisions and reads Git objects for native analysis and historical comparisons."
    binds = [impl.Bind {code = [impl.Package("gix")]}]
}

ael.Extern("tree_sitter") {
    title = "Tree-sitter parsers"
    statement = "Parses supported languages into syntax trees for the native source index."
    binds = [
        impl.Bind {
            code = [impl.Package("tree-sitter"), impl.Package("tree-sitter-c"), impl.Package("tree-sitter-cuda"), impl.Package("tree-sitter-c-sharp"), impl.Package("tree-sitter-elixir"), impl.Package("tree-sitter-gdscript"), impl.Package("tree-sitter-go"), impl.Package("tree-sitter-java"), impl.Package("tree-sitter-luau"), impl.Package("tree-sitter-python"), impl.Package("tree-sitter-rust"), impl.Package("tree-sitter-solidity"), impl.Package("tree-sitter-typescript")]
        }
    ]
}

ael.Extern("kcl_runner") {
    title = "KCL runtime"
    statement = "Evaluates workspace packages against the schemas supplied by the compiler."
    binds = [
        impl.Bind {
            code = [impl.Package("kcl-runner"), impl.Package("kcl-parser"), impl.Package("kcl-ast"), impl.Package("kcl-error")]
        }
    ]
}

ael.Extern("node_fs") {
    title = "Node filesystem"
    statement = "Provides host file access for build scripts and command-line tooling."
    binds = [impl.Bind {code = [impl.Package("node:fs")]}]
}

ael.Extern("node_processes") {
    title = "Node subprocesses"
    statement = "Runs local executables for packaging, schema generation and integration tests."
    binds = [impl.Bind {code = [impl.Package("node:child_process"), impl.Package("child_process")]}]
}
