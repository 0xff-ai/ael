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
    parent = ref.component("core")
    satisfies = [ref.requirement("deterministic_verification")]
    forbids = [
        ael.Forbid(ref.component("ael_kcl")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_ast")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_langs")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_engine")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_cli")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("kcl_runner")) {per = [ref.decision("layered_workspace")]}
    ]
}

impl.Bind(ref.component("ael_model")) {
    code = [impl.glob("crates/ael-model/**")]
}

ael.Component("ael_ast") {
    title = "Grammar-free AST core"
    statement = "Defines Language and ProjectModel traits, Tree-sitter query builders, source sets and the neutral SymbolIndex without concrete language grammars or manifest parsers."
    parent = ref.component("core")
    preserves = [ref.invariant("language_pack_isolation")]
    uses = [
        ref.component("tree_sitter")
    ]
    forbids = [
        ael.Forbid(ref.component("ael_langs")) {per = [ref.decision("isolated_language_packs")]}
        ael.Forbid(ref.component("ael_model")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_kcl")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_engine")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_cli")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("kcl_runner")) {per = [ref.decision("neutral_index")]}
    ]
}

impl.Bind(ref.component("ael_ast")) {
    code = [impl.glob("crates/ael-ast/**")]
}

ael.Component("ael_langs") {
    title = "Built-in language catalog"
    statement = "Registers enabled built-in language packs into an ael-ast Registry without re-exporting core AST types."
    parent = ref.component("core")
    preserves = [ref.invariant("language_pack_isolation")]
    uses = [
        ref.component("ael_ast")
        ref.component("ael_lang_c")
        ref.component("ael_lang_csharp")
        ref.component("ael_lang_gdscript")
        ref.component("ael_lang_cuda")
        ref.component("ael_lang_elixir")
        ref.component("ael_lang_go")
        ref.component("ael_lang_java")
        ref.component("ael_lang_luau")
        ref.component("ael_lang_python")
        ref.component("ael_lang_rust")
        ref.component("ael_lang_solidity")
        ref.component("ael_lang_typescript")
    ]
    forbids = [
        ael.Forbid(ref.component("ael_model")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_kcl")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_engine")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("ael_cli")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("neutral_index")]}
        ael.Forbid(ref.component("kcl_runner")) {per = [ref.decision("neutral_index")]}
    ]
}

impl.Bind(ref.component("ael_langs")) {
    code = [impl.glob("crates/ael-langs/**")]
}

_lang_packs = [
    "ael_lang_c", "ael_lang_cuda", "ael_lang_csharp", "ael_lang_elixir", "ael_lang_gdscript", "ael_lang_go", "ael_lang_java", "ael_lang_luau", "ael_lang_python", "ael_lang_rust"
    "ael_lang_solidity"
    "ael_lang_typescript"
]

_forbid_others = lambda self_id: str, extras: [str] = [] -> [ael.Forbid] {
    [
        ael.Forbid(ref.component(other)) {per = [ref.decision("isolated_language_packs")]}
        for other in extras + _lang_packs
        if other != self_id
    ]
}

ael.Component("ael_project_npm") {
    title = "Shared npm project model"
    statement = "Discovers and parses package.json, pnpm-workspace.yaml and tsconfig.json manifests for npm-ecosystem language packs."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast")]
    forbids = _forbid_others("ael_project_npm") + [
        ael.Forbid(ref.component("tree_sitter")) {per = [ref.decision("isolated_language_packs")]}
    ]
}

impl.Bind(ref.component("ael_project_npm")) {
    code = [impl.glob("crates/ael-project-npm/**")]
}

ael.Component("ael_lang_c") {
    title = "C language pack"
    statement = "Extracts C and header declarations, comment labels and preprocessor include edges."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_c", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_c")) {code = [impl.glob("crates/ael-lang-c/**")]}

ael.Component("ael_lang_csharp") {
    title = "C# language pack"
    statement = "Extracts C# namespaces, types, members and using directives and resolves namespace targets."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_csharp", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_csharp")) {code = [impl.glob("crates/ael-lang-csharp/**")]}
ael.Component("ael_lang_gdscript") {
    title = "GDScript language pack"
    statement = "Extracts GDScript classes, signals, methods and resource preloads and resolves Godot paths."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_gdscript", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_gdscript")) {code = [impl.glob("crates/ael-lang-gdscript/**")]}
ael.Component("ael_lang_cuda") {
    title = "CUDA language pack"
    statement = "Extracts explicit device and global CUDA functions and comment labels."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_cuda", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_cuda")) {code = [impl.glob("crates/ael-lang-cuda/**")]}
ael.Component("ael_lang_elixir") {
    title = "Elixir language pack"
    statement = "Extracts Elixir modules, protocols, implementations, functions, types and ExUnit anchors and resolves lexical scopes and mix.exs projects."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_elixir", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_elixir")) {code = [impl.glob("crates/ael-lang-elixir/**")]}

ael.Component("ael_lang_go") {
    title = "Go language pack"
    statement = "Extracts Go packages, types, methods and imports and resolves go.mod and go.work modules."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_go", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_go")) {code = [impl.glob("crates/ael-lang-go/**")]}

ael.Component("ael_lang_java") {
    title = "Java language pack"
    statement = "Extracts Java packages, types, members and imports and resolves declared package providers across modules."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_java", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_java")) {code = [impl.glob("crates/ael-lang-java/**")]}
ael.Component("ael_lang_luau") {
    title = "Luau language pack"
    statement = "Extracts Luau bindings, exported types, functions and require calls and resolves module paths."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_luau", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_luau")) {code = [impl.glob("crates/ael-lang-luau/**")]}

ael.Component("ael_lang_python") {
    title = "Python language pack"
    statement = "Extracts Python classes, functions, typing guards and imports and resolves pyproject.toml and source roots."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_python", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_python")) {code = [impl.glob("crates/ael-lang-python/**")]}

ael.Component("ael_lang_rust") {
    title = "Rust language pack"
    statement = "Extracts Rust declarations, trait contracts and path references and resolves Cargo workspace and crate dependencies."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_rust", ["ael_project_npm"])
}

impl.Bind(ref.component("ael_lang_rust")) {code = [impl.glob("crates/ael-lang-rust/**")]}

ael.Component("ael_lang_solidity") {
    title = "Solidity language pack"
    statement = "Extracts Solidity contracts, interfaces, libraries and imports and resolves Foundry remappings and npm packages."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("ael_project_npm"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_solidity")
}

impl.Bind(ref.component("ael_lang_solidity")) {code = [impl.glob("crates/ael-lang-solidity/**")]}

ael.Component("ael_lang_typescript") {
    title = "TypeScript language pack"
    statement = "Extracts TypeScript and JavaScript declarations, test blocks and module bindings and resolves barrels and OXC workspace paths."
    parent = ref.component("ael_langs")
    visibility = "internal"
    uses = [ref.component("ael_ast"), ref.component("ael_project_npm"), ref.component("tree_sitter")]
    forbids = _forbid_others("ael_lang_typescript")
}

impl.Bind(ref.component("ael_lang_typescript")) {code = [impl.glob("crates/ael-lang-typescript/**")]}

ael.Component("ael_kcl") {
    title = "Workspace compiler"
    statement = "Discovers authored packages, supplies built-in schemas and lowers KCL declarations into a typed workspace."
    parent = ref.component("core")
    implements = [ref.interface("workspace_format")]
    uses = [
        ref.component("ael_model")
        ref.component("kcl_runner")
    ]
    forbids = [
        ael.Forbid(ref.component("ael_engine")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("ael_ast")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("ael_langs")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("tree_sitter")) {per = [ref.decision("portable_projection")]}
    ]
}

impl.Bind(ref.component("ael_kcl")) {
    code = [impl.glob("crates/ael-kcl/**")]
}

ael.Component("ael_engine") {
    title = "AEL Engine"
    statement = "Joins a workspace graph with source and Git evidence to answer queries, evaluate changes and record pins."
    parent = ref.component("core")
    implements = [ref.interface("engine_api")]
    uses = [
        ref.component("ael_model")
        ref.component("ael_kcl")
        ref.component("ael_ast")
        ref.component("ael_langs")
        ref.component("gix")
        ael.Use(ref.component("ael_testkit")) {purpose = "Builds isolated middleware repositories in contract tests only."}
    ]
    forbids = [
        ael.Forbid(ref.component("ael_cli")) {per = [ref.decision("layered_workspace")]}
    ]
}

impl.Bind(ref.component("ael_engine")) {
    code = [impl.glob("crates/ael-engine/**")]
}

ael.Component("cli_and_dist") {
    title = "CLI and distribution"
    statement = "Delivers the native command, agent integrations and release packages to developers and automation."
}

ael.Component("ael_cli") {
    title = "Command line and daemon"
    statement = "Runs commands and hooks, installs integrations and serves worktree sessions over local control and Workbench transports."
    parent = ref.component("cli_and_dist")
    implements = [ref.interface("command_line"), ref.interface("local_control"), ref.interface("workbench_reports")]
    consumes = [ref.interface("engine_api")]
    uses = [
        ref.component("ael_engine")
        ref.component("ael_model")
    ]
    forbids = [
        ael.Forbid(ref.component("ael_ast")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_langs")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("ael_kcl")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("tree_sitter")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("kcl_runner")) {per = [ref.decision("layered_workspace")]}
        ael.Forbid(ref.component("workbench")) {per = [ref.decision("layered_workspace")]}
    ]
}

impl.Bind(ref.component("ael_cli")) {
    code = [impl.glob("crates/ael-cli/**")]
}

ael.Component("ael_wasm") {
    title = "WASI compiler"
    statement = "Projects a spec into a Workbench bundle in environments without native indexing and Git support."
    runtime = "wasm32-wasip1"
    implements = [ref.interface("workbench_reports")]
    uses = [
        ref.component("ael_kcl")
        ref.component("ael_model")
    ]
    forbids = [
        ael.Forbid(ref.component("ael_engine")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("ael_ast")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("ael_langs")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("portable_projection")]}
        ael.Forbid(ref.component("tree_sitter")) {per = [ref.decision("portable_projection")]}
    ]
}

impl.Bind(ref.component("ael_wasm")) {
    code = [impl.glob("crates/ael-wasm/**")]
}

ael.Component("ael_testkit") {
    title = "Rust test support"
    statement = "Provides isolated repositories and reusable middleware for exercising real workspaces in Rust tests."
    uses = [ref.component("gix")]
}

impl.Bind(ref.component("ael_testkit")) {
    code = [impl.glob("crates/ael-testkit/src/**")]
}

ael.Component("workbench") {
    title = "AEL Workbench"
    statement = "Coordinates navigation, workspace selection, perspectives and overlays for people exploring a specification."
    satisfies = [ref.requirement("explore_workspace")]
    preserves = [ref.invariant("selection_survives_navigation")]
    forbids = [
        ael.Forbid(ref.component("core")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("ael_cli")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("gix")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("tree_sitter")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("kcl_runner")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("node_fs")) {per = [ref.decision("browser_report_boundary")]}
        ael.Forbid(ref.component("node_processes")) {per = [ref.decision("browser_report_boundary")]}
    ]
    uses = [
        ref.component("workspace_data")
        ref.component("reader")
        ref.component("atlas")
        ref.component("diagrams")
        ref.component("presentation")
        ref.component("theme")
    ]
}

impl.Bind(ref.component("workbench")) {
    code = [impl.glob("ui/src/*.ts"), impl.glob("ui/src/*.tsx"), impl.glob("ui/src/app/**"), impl.glob("ui/src/chrome/**")]
}

ael.Component("workspace_data") {
    title = "Workbench data access"
    statement = "Translates live responses, static snapshots and browser compilation into a common graph and query model."
    parent = ref.component("workbench")
    consumes = [ref.interface("workbench_reports")]
    uses = [
        ref.component("theme")
    ]
}

impl.Bind(ref.component("workspace_data")) {
    code = [impl.glob("ui/src/ael/**")]
}

ael.Component("reader") {
    title = "Reading and review"
    statement = "Renders specification documents, edit contracts, provenance and diagnostics with links to the underlying evidence."
    parent = ref.component("workbench")
    uses = [
        ref.component("workspace_data")
        ref.component("presentation")
        ref.component("diagrams")
        ref.component("theme")
    ]
}

impl.Bind(ref.component("reader")) {
    code = [impl.glob("ui/src/document/**"), impl.glob("ui/src/reading/**"), impl.glob("ui/src/review/**")]
}

ael.Component("atlas") {
    title = "Architecture atlas"
    statement = "Projects components, relationships and flows onto a navigable map with expandable scopes and highlights."
    parent = ref.component("workbench")
    uses = [
        ref.component("workspace_data")
        ref.component("diagrams")
        ref.component("presentation")
    ]
}

impl.Bind(ref.component("atlas")) {
    code = [impl.glob("ui/src/atlas/**")]
}

ael.Component("diagrams") {
    title = "Relationship diagrams"
    statement = "Lays out flow steps, dependency boundaries and the effects of graph changes for Workbench views."
    parent = ref.component("workbench")
    uses = [
        ref.component("workspace_data")
        ref.component("presentation")
        ael.Use(ref.component("ui_tooling")) {purpose = "Enumerates captured workspace graphs in layout tests."}
    ]
}

impl.Bind(ref.component("diagrams")) {
    code = [impl.glob("ui/src/diagrams/**")]
}

ael.Component("presentation") {
    title = "Shared presentation"
    statement = "Renders shared domain values, file links and controls across Workbench views."
    parent = ref.component("workbench")
    uses = [
        ref.component("workspace_data")
        ref.component("theme")
    ]
}

impl.Bind(ref.component("presentation")) {
    code = [impl.glob("ui/src/atoms/**")]
}

ael.Component("ui_tooling") {
    title = "Workbench tooling"
    statement = "Builds and exports the Workbench, generates schema bindings and captures live test data."
    uses = [
        ref.component("node_fs")
        ref.component("node_processes")
        ref.component("workspace_data")
    ]
}

impl.Bind(ref.component("ui_tooling")) {
    code = [impl.glob("ui/*.ts"), impl.glob("ui/scripts/**"), impl.glob("ui/src/testing/**")]
}

ael.Component("delivery") {
    title = "Release and CI tooling"
    statement = "Runs repository gates, coordinates releases and stages platform packages for distribution."
    parent = ref.component("cli_and_dist")
    uses = [ref.component("node_fs")]
}

impl.Bind(ref.component("delivery")) {
    code = [impl.glob("scripts/**"), impl.glob("npm/scripts/**")]
}

ael.Component("npm_launcher") {
    title = "Platform launcher"
    statement = "Locates the packaged executable for the current platform and passes through command arguments."
    parent = ref.component("cli_and_dist")
    uses = [ref.component("node_processes")]
    consumes = [ref.interface("command_line")]
}

impl.Bind(ref.component("npm_launcher")) {
    code = [impl.glob("npm/ael/**")]
}

ael.Component("pi_extension") {
    title = "Pi integration"
    statement = "Connects Pi session events to the AEL command line for repository guidance and verification."
    parent = ref.component("cli_and_dist")
    consumes = [ref.interface("command_line")]
}

impl.Bind(ref.component("pi_extension")) {
    code = [impl.glob("npm/pi-ael/**")]
}

ael.Component("theme") {
    title = "Display preferences"
    statement = "Adapts the Workbench to the selected theme, viewport and device preferences."
    parent = ref.component("workbench")
}

impl.Bind(ref.component("theme")) {
    code = [impl.glob("ui/src/theme/**")]
}

ael.Component("gix") {
    title = "Git object access"
    statement = "Resolves repository revisions and reads Git objects for native analysis and historical comparisons."
    external = True
}

impl.Bind(ref.component("gix")) {code = [impl.package("gix")]}

ael.Component("tree_sitter") {
    title = "Tree-sitter parsers"
    statement = "Parses supported languages into syntax trees for the native source index."
    external = True
}

impl.Bind(ref.component("tree_sitter")) {
    code = [impl.package("tree-sitter"), impl.package("tree-sitter-c"), impl.package("tree-sitter-cuda"), impl.package("tree-sitter-c-sharp"), impl.package("tree-sitter-elixir"), impl.package("tree-sitter-gdscript"), impl.package("tree-sitter-go"), impl.package("tree-sitter-java"), impl.package("tree-sitter-luau"), impl.package("tree-sitter-python"), impl.package("tree-sitter-rust"), impl.package("tree-sitter-solidity"), impl.package("tree-sitter-typescript")]
}

ael.Component("kcl_runner") {
    title = "KCL runtime"
    statement = "Evaluates workspace packages against the schemas supplied by the compiler."
    external = True
}

impl.Bind(ref.component("kcl_runner")) {code = [impl.package("kcl-runner"), impl.package("kcl-parser"), impl.package("kcl-ast"), impl.package("kcl-error")]}

ael.Component("node_fs") {
    title = "Node filesystem"
    statement = "Provides host file access for build scripts and command-line tooling."
    external = True
}

impl.Bind(ref.component("node_fs")) {code = [impl.package("node:fs")]}

ael.Component("node_processes") {
    title = "Node subprocesses"
    statement = "Runs local executables for packaging, schema generation and integration tests."
    external = True
}

impl.Bind(ref.component("node_processes")) {code = [impl.package("node:child_process"), impl.package("child_process")]}
