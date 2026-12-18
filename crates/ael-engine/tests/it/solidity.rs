//! End-to-end `ael-engine` integration tests for Solidity (Foundry & Hardhat) repositories.

use std::collections::BTreeSet;
use std::path::Path;

use ael_engine::{
    CheckOptions, DiffTarget, Engine, EngineConfig, GitRev, ScanOptions, collect_auto_ignores,
};
use ael_model::Rule;
use ael_testkit::TestRepo;

const KCL_IMPORTS: &str = "import ael\nimport ael.impl\nimport ael.ref";

fn kcl(body: &str) -> String {
    format!("{KCL_IMPORTS}\n\n{body}")
}

#[test]
fn foundry_project_enforces_boundaries_anchors_and_verified_by_bindings() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("vault-protocol", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") {
    title = "Core Vault"
    statement = "Core accounting and custody contracts."
    forbids = [ref.component("periphery"), ref.component("forge_std")]
}

ael.Component("periphery") {
    title = "Periphery Router"
    statement = "User-facing routing contracts."
    forbids = [ref.component("oz")]
}

ael.Component("oz") {
    title = "OpenZeppelin Contracts"
    statement = "External OpenZeppelin contract library."
    external = True
}

ael.Component("forge_std") {
    title = "Forge Standard Library"
    statement = "Foundry test utilities forbidden in production core."
    external = True
}

ael.Operation(ref.component("core"), "deposit") {
    title = "Deposit"
    statement = "Accepts deposits into the vault."
    preserves = [ref.invariant("owner-gated")]
}

ael.Invariant("owner-gated") {
    title = "Owner gated"
    category = "safety"
    statement = "Privileged vault operations require onlyOwner and emit Deposit."
    scope = [ref.component("core").operation("deposit")]
}

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/core/**")]
}

impl.Bind(ref.component("periphery")) {
    owns = [impl.glob("src/periphery/**")]
}

impl.Bind(ref.component("oz")) {
    packages = ["@openzeppelin/contracts"]
}

impl.Bind(ref.component("forge_std")) {
    packages = ["forge-std"]
}

impl.Bind(ref.component("core").operation("deposit")) {
    code = [
        impl.symbol("Vault::deposit", file = "src/core/Vault.sol"),
        impl.symbol("Vault.deposit", file = "src/core/Vault.sol"),
        impl.symbol("Vault::onlyOwner", file = "src/core/Vault.sol"),
        impl.symbol("Vault::Deposit", file = "src/core/Vault.sol"),
    ]
}

impl.Bind(ref.invariant("owner-gated")) {
    verified_by = [
        impl.symbol("VaultTest::test_Deposit", file = "test/Vault.t.sol"),
    ]
}
"#),
        )
        .write(
            "foundry.toml",
            "[profile.default]\nsrc = \"src\"\ntest = \"test\"\n",
        )
        .write(
            "remappings.txt",
            "@periphery/=src/periphery/\n@core/=src/core/\n",
        )
        .write(
            "src/core/Vault.sol",
            r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Vault {
    address public owner;
    event Deposit(address indexed user, uint256 amount);

    modifier onlyOwner() {
        require(msg.sender == owner);
        _;
    }

    function deposit(uint256 amount) external onlyOwner {
        emit Deposit(msg.sender, amount);
    }
}
"#,
        )
        .write(
            "src/periphery/Router.sol",
            r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "@core/Vault.sol";

contract Router {
    function route(Vault v, uint256 amount) external {
        v.deposit(amount);
    }
}
"#,
        )
        .write(
            "test/Vault.t.sol",
            r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "forge-std/Test.sol";
import "@core/Vault.sol";

contract VaultTest is Test {
    function test_Deposit() public {
        Vault v = new Vault();
        v.deposit(1);
    }
}
"#,
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let clean = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(
        clean.error_count(),
        0,
        "clean Foundry project should pass with 0 errors (and *.t.sol must not trigger bind/unowned-file): {clean:?}"
    );
    assert!(
        clean.diagnostics().iter().all(|d| !matches!(
            d.rule,
            Rule::BindUnownedFile | Rule::BindBrokenAnchor | Rule::BindMissingVerifier
        )),
        "{clean:?}"
    );
    let eval = clean.evaluated().expect("evaluated check");
    assert_eq!(eval.resolved_verifiers, 1, "{clean:?}");
    assert_eq!(eval.total_verifiers, 1, "{clean:?}");

    // Introduce forbidden imports:
    // 1. Core imports periphery via Foundry `remappings.txt` (`@periphery/Router.sol`) AND `forge-std/console2.sol`.
    // 2. Periphery imports forbidden external `@openzeppelin/contracts/token/ERC20/ERC20.sol`.
    repo.write(
        "src/core/Vault.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "@periphery/Router.sol";
import "forge-std/console2.sol";

contract Vault {
    address public owner;
    event Deposit(address indexed user, uint256 amount);

    modifier onlyOwner() {
        require(msg.sender == owner);
        _;
    }

    function deposit(uint256 amount) external onlyOwner {
        emit Deposit(msg.sender, amount);
    }
}
"#,
    )
    .write(
        "src/periphery/Router.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "@core/Vault.sol";
import "@openzeppelin/contracts/token/ERC20/ERC20.sol";

contract Router {
    function route(Vault v, uint256 amount) external {
        v.deposit(amount);
    }
}
"#,
    );

    let violations = engine.check(&CheckOptions::default()).unwrap();
    let forbidden: Vec<_> = violations
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .collect();
    assert_eq!(forbidden.len(), 3, "{violations:?}");
    assert!(
        forbidden.iter().any(|d| {
            d.loc.as_ref().unwrap().file == Path::new("src/core/Vault.sol")
                && d.message.contains("component.periphery")
        }),
        "{forbidden:?}"
    );
    assert!(
        forbidden.iter().any(|d| {
            d.loc.as_ref().unwrap().file == Path::new("src/core/Vault.sol")
                && d.message.contains("component.forge_std")
        }),
        "{forbidden:?}"
    );
    assert!(
        forbidden.iter().any(|d| {
            d.loc.as_ref().unwrap().file == Path::new("src/periphery/Router.sol")
                && d.message.contains("component.oz")
        }),
        "{forbidden:?}"
    );
}

#[test]
fn overloaded_solidity_functions_anchor_lock_and_detect_drift_on_either_overload() {
    let mut repo = TestRepo::new();
    let initial_token = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Token {
    event Transfer(address indexed from, address indexed to, uint256 value);
    event Transfer(address indexed to, uint256 value);

    function transfer(address to, uint256 amount) external returns (bool) {
        emit Transfer(msg.sender, to, amount);
        return true;
    }

    function transfer(address to) external returns (bool) {
        emit Transfer(to, 1);
        return true;
    }
}
"#;

    repo.with_kcl_mod("token-overloads", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("token") {
    title = "Token"
    statement = "ERC20-like token with overloaded transfer."
}

ael.Operation(ref.component("token"), "transfer") {
    title = "Transfer"
    statement = "Transfers tokens using either overload."
    preserves = [ref.invariant("conservation")]
}

ael.Invariant("conservation") {
    title = "Conservation"
    category = "safety"
    statement = "Transfers conserve total supply."
    scope = [ref.component("token").operation("transfer")]
}

impl.Bind(ref.component("token")) {
    owns = [impl.glob("src/**")]
}

impl.Bind(ref.component("token").operation("transfer")) {
    code = [
        impl.symbol("Token::transfer", file = "src/Token.sol"),
        impl.symbol("Token::Transfer", file = "src/Token.sol"),
    ]
}
"#),
        )
        .write("src/Token.sol", initial_token);

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let initial = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(
        initial.error_count(),
        0,
        "overloaded Token::transfer and Token::Transfer must anchor cleanly without ambiguity: {initial:?}"
    );
    engine
        .lock()
        .expect("locking overloaded Solidity anchors must succeed");
    let base = GitRev::parse(repo.commit("locked overloaded token")).unwrap();

    // 1. Body edit inside the SECOND overload triggers invariant drift against base.
    repo.write(
        "src/Token.sol",
        &initial_token.replace("emit Transfer(to, 1);", "emit Transfer(to, 2);"),
    );
    let body_diff = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert!(
        body_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftInvariantChanged),
        "editing body of second overload must trigger DriftInvariantChanged: {body_diff:?}"
    );

    // 2. Signature edit on the FIRST overload triggers DriftSignatureChanged against lockfile.
    repo.write(
        "src/Token.sol",
        &initial_token.replace(
            "function transfer(address to, uint256 amount) external returns (bool)",
            "function transfer(address to, uint128 amount) external returns (bool)",
        ),
    );
    let sig_first = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        sig_first
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged),
        "editing signature of first overload must trigger DriftSignatureChanged: {sig_first:?}"
    );

    // 3. Signature edit on the SECOND overload also triggers DriftSignatureChanged against lockfile.
    repo.write(
        "src/Token.sol",
        &initial_token.replace(
            "function transfer(address to) external returns (bool)",
            "function transfer(address to) public returns (bool)",
        ),
    );
    let sig_second = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        sig_second
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged),
        "editing signature of second overload must trigger DriftSignatureChanged: {sig_second:?}"
    );
}

#[test]
fn non_relative_normalization_and_alias_to_external_remappings_enforce_forbids() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("forbid-hardening", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Internal core contracts."
}

ael.Component("app") {
    title = "App"
    statement = "Application contracts."
    forbids = [
        ref.component("core"),
        ref.component("hardhat"),
        ref.component("oz_npm"),
        ref.component("oz_submodule"),
        ref.component("oz_alias"),
    ]
}

ael.Component("hardhat") {
    title = "Hardhat"
    statement = "Hardhat dev console."
    external = True
}

ael.Component("oz_npm") {
    title = "OpenZeppelin npm"
    statement = "OpenZeppelin via npm."
    external = True
}
impl.Bind(ref.component("oz_npm")) { packages = ["@openzeppelin/contracts"] }

ael.Component("oz_submodule") {
    title = "OpenZeppelin submodule"
    statement = "OpenZeppelin via Foundry git submodule."
    external = True
}
impl.Bind(ref.component("oz_submodule")) { packages = ["openzeppelin-contracts"] }

ael.Component("oz_alias") {
    title = "OpenZeppelin alias"
    statement = "Remapped alias prefix."
    external = True
}
impl.Bind(ref.component("oz_alias")) { packages = ["@oz-alias"] }

impl.Bind(ref.component("core")) { owns = [impl.glob("packages/core/contracts/**")] }
impl.Bind(ref.component("app")) { owns = [impl.glob("packages/app/contracts/**")] }
"#),
        )
        .write(
            "package.json",
            r#"{"name": "mono", "workspaces": ["packages/*"]}"#,
        )
        .write("packages/core/package.json", r#"{"name": "@acme/core"}"#)
        .write(
            "packages/core/contracts/Vault.sol",
            "pragma solidity ^0.8.24;\ncontract Vault {}\n",
        )
        .write("packages/app/package.json", r#"{"name": "@acme/app"}"#)
        .write(
            "packages/app/foundry.toml",
            r#"[profile.default]
libs = ["lib"]
remappings = [
    "@oz-sub/=lib/openzeppelin-contracts/contracts/",
    "@oz-alias/=lib/other-vendor/contracts/",
    "@oz-npm/=node_modules/@openzeppelin/contracts/",
]
"#,
        )
        .write(
            "packages/app/contracts/Router.sol",
            r#"pragma solidity ^0.8.24;
import "@openzeppelin/contracts/../../hardhat/console.sol";
import "@openzeppelin/./contracts/token/ERC20/ERC20.sol";
import "@openzeppelin//contracts/token/ERC20/ERC20.sol";
import "@acme//core/contracts/Vault.sol";
import "@oz-sub/token/ERC20/ERC20.sol";
import "@oz-alias/token/ERC20/ERC20.sol";
import "@oz-npm/token/ERC20/ERC20.sol";

contract Router {}
"#,
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let mut forbidden: Vec<(u64, String)> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .map(|d| (d.loc.as_ref().unwrap().line, d.message.clone()))
        .collect();
    forbidden.sort_by_key(|(line, _)| *line);

    assert_eq!(forbidden.len(), 7, "{report:?}");
    // Line 2: `@openzeppelin/contracts/../../hardhat/console.sol` -> `hardhat`, NOT `oz_npm`!
    assert_eq!(forbidden[0].0, 2);
    assert!(
        forbidden[0].1.contains("component.hardhat")
            && !forbidden[0].1.contains("component.oz_npm"),
        "{:?}",
        forbidden[0]
    );
    // Lines 3 & 4: dot and double-slash variants normalize to `@openzeppelin/contracts/...`
    assert_eq!(forbidden[1].0, 3);
    assert!(
        forbidden[1].1.contains("component.oz_npm"),
        "{:?}",
        forbidden[1]
    );
    assert_eq!(forbidden[2].0, 4);
    assert!(
        forbidden[2].1.contains("component.oz_npm"),
        "{:?}",
        forbidden[2]
    );
    // Line 5: `@acme//core/contracts/Vault.sol` resolves to internal `component.core`
    assert_eq!(forbidden[3].0, 5);
    assert!(
        forbidden[3].1.contains("component.core"),
        "{:?}",
        forbidden[3]
    );
    // Line 6: `@oz-sub/...` remapped to unindexed `lib/openzeppelin-contracts/...` caught by `openzeppelin-contracts`
    assert_eq!(forbidden[4].0, 6);
    assert!(
        forbidden[4].1.contains("component.oz_submodule"),
        "{:?}",
        forbidden[4]
    );
    // Line 7: `@oz-alias/...` caught by alias specifier `@oz-alias`
    assert_eq!(forbidden[5].0, 7);
    assert!(
        forbidden[5].1.contains("component.oz_alias"),
        "{:?}",
        forbidden[5]
    );
    // Line 8: `@oz-npm/...` remapped to `node_modules/@openzeppelin/contracts/...` caught by `@openzeppelin/contracts`
    assert_eq!(forbidden[6].0, 8);
    assert!(
        forbidden[6].1.contains("component.oz_npm"),
        "{:?}",
        forbidden[6]
    );
}

#[test]
fn foundry_manifest_only_edits_invalidate_warm_engine_and_gate_git_diff() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("vault-diff", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("caller") {
    title = "Caller"
    statement = "Caller component."
    forbids = [ref.component("secret")]
}
ael.Component("allowed") {
    title = "Allowed"
    statement = "Allowed target."
}
ael.Component("secret") {
    title = "Secret"
    statement = "Forbidden internal target."
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("allowed")) { owns = [impl.glob("src/allowed/**")] }
impl.Bind(ref.component("secret")) { owns = [impl.glob("src/secret/**")] }
"#),
        )
        .write(
            "foundry.toml",
            "[profile.default]\nremappings = [\"@dep/=src/allowed/\"]\n",
        )
        .write("remappings.txt", "@dep/=src/allowed/\n")
        .write("src/allowed/Target.sol", "contract Target {}\n")
        .write("src/secret/Target.sol", "contract Target {}\n")
        .write(
            "src/caller/App.sol",
            "pragma solidity ^0.8.24;\nimport \"@dep/Target.sol\";\ncontract App {}\n",
        );

    let base = GitRev::parse(repo.commit("Allowed remapping")).unwrap();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // Warm check starts clean.
    let initial = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(initial.error_count(), 0, "{initial:?}");

    // 1. Edit ONLY `remappings.txt` (do NOT touch any `.sol` file!) to point `@dep/` at `src/secret/`.
    repo.write("remappings.txt", "@dep/=src/secret/\n");
    let warm_after_txt = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(warm_after_txt.error_count(), 1, "{warm_after_txt:?}");
    assert_eq!(warm_after_txt.diagnostics()[0].rule, Rule::ArchForbiddenDep);

    let worktree_diff = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert!(worktree_diff.has_breaking_changes(), "{worktree_diff:?}");
    let [finding] = worktree_diff.drift_findings.as_slice() else {
        panic!("expected single drift finding, got: {worktree_diff:?}");
    };
    assert_eq!(finding.rule, Rule::ArchForbiddenDep);
    assert!(finding.message.contains("component.secret"), "{finding:?}");
    assert_eq!(
        finding.loc.as_ref().unwrap().file,
        Path::new("src/caller/App.sol")
    );
    assert_eq!(finding.loc.as_ref().unwrap().line, 2);

    let head = GitRev::parse(repo.commit("Remapping points to secret")).unwrap();
    let rev_diff = engine
        .diff(&base, &DiffTarget::Revision(head.clone()))
        .unwrap();
    assert!(rev_diff.has_breaking_changes(), "{rev_diff:?}");
    assert_eq!(rev_diff.drift_findings.len(), 1, "{rev_diff:?}");
    assert_eq!(rev_diff.drift_findings[0].rule, Rule::ArchForbiddenDep);

    // 2. Remove `remappings.txt` and switch ONLY `foundry.toml` between allowed and secret.
    repo.remove("remappings.txt");
    let after_remove = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(
        after_remove.error_count(),
        0,
        "removing remappings.txt falls back to allowed foundry.toml: {after_remove:?}"
    );
    let base_toml = GitRev::parse(repo.commit("foundry.toml only, allowed")).unwrap();

    repo.write(
        "foundry.toml",
        "[profile.default]\nremappings = [\"@dep/=src/secret/\"]\n",
    );
    let warm_after_toml = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(warm_after_toml.error_count(), 1, "{warm_after_toml:?}");
    assert_eq!(
        warm_after_toml.diagnostics()[0].rule,
        Rule::ArchForbiddenDep
    );

    let toml_diff = engine.diff(&base_toml, &DiffTarget::Worktree).unwrap();
    assert!(toml_diff.has_breaking_changes(), "{toml_diff:?}");
    assert_eq!(toml_diff.drift_findings.len(), 1, "{toml_diff:?}");
    assert_eq!(toml_diff.drift_findings[0].rule, Rule::ArchForbiddenDep);
}

#[test]
fn hardhat_monorepo_checks_workspace_boundaries_external_hardhat_and_auto_ignores_config() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("hardhat-mono", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Core protocol contracts."
}
ael.Component("app") {
    title = "App"
    statement = "Application contracts."
    forbids = [ref.component("core"), ref.component("hardhat")]
}
ael.Component("hardhat") {
    title = "Hardhat Console"
    statement = "Hardhat dev console forbidden in production contracts."
    external = True
}
impl.Bind(ref.component("core")) { owns = [impl.glob("packages/core/contracts/**")] }
impl.Bind(ref.component("app")) { owns = [impl.glob("packages/app/contracts/**")] }
"#),
        )
        .write(
            "package.json",
            r#"{"name": "hardhat-mono", "workspaces": ["packages/*"]}"#,
        )
        .write(
            "hardhat.config.ts",
            "export default { solidity: '0.8.24' };\n",
        )
        .write("packages/core/package.json", r#"{"name": "@acme/core"}"#)
        .write(
            "packages/core/contracts/Vault.sol",
            "pragma solidity ^0.8.24;\ncontract Vault {}\n",
        )
        .write("packages/app/package.json", r#"{"name": "@acme/app"}"#)
        .write(
            "packages/app/contracts/Router.sol",
            r#"pragma solidity ^0.8.24;
import "@acme/core/contracts/Vault.sol";
import "hardhat/console.sol";

contract Router {}
"#,
        );

    let auto_ignores = collect_auto_ignores(repo.root(), &[]);
    assert!(
        auto_ignores.iter().any(|g| g == "hardhat.config.ts"),
        "collect_auto_ignores should include hardhat.config.ts: {auto_ignores:?}"
    );

    // Ignore hardhat.config.ts in kcl.mod (as `ael init` does) and verify check catches both forbids.
    repo.spec(
        "kcl.mod",
        r#"[package]
name = "hardhat-mono"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
ignore = ["hardhat.config.ts"]
"#,
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        report
            .diagnostics()
            .iter()
            .all(|d| d.rule != Rule::BindUnownedFile),
        "{report:?}"
    );
    let forbidden: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .collect();
    assert_eq!(forbidden.len(), 2, "{report:?}");
    assert!(
        forbidden
            .iter()
            .any(|d| d.message.contains("component.core") && d.loc.as_ref().unwrap().line == 2),
        "{forbidden:?}"
    );
    assert!(
        forbidden
            .iter()
            .any(|d| d.message.contains("component.hardhat") && d.loc.as_ref().unwrap().line == 3),
        "{forbidden:?}"
    );
}

#[test]
fn foundry_auto_ignores_libs_and_dependencies_only_when_foundry_toml_exists() {
    // 1. Foundry repo with custom libs + Soldeer `dependencies/` directory.
    let foundry_repo = TestRepo::non_git();
    foundry_repo
        .write(
            "foundry.toml",
            "[profile.default]\nlibs = [\"lib\", \"vendor_libs\"]\n",
        )
        .write("lib/forge-std/src/Test.sol", "contract Test {}\n")
        .write("vendor_libs/solmate/src/ERC20.sol", "contract ERC20 {}\n")
        .write("dependencies/oz-5.0/ERC20.sol", "contract OzERC20 {}\n")
        .write("src/Vault.sol", "contract Vault {}\n");

    let foundry_ignores = collect_auto_ignores(foundry_repo.root(), &[]);
    for expected in ["lib/**", "vendor_libs/**", "dependencies/**"] {
        assert!(
            foundry_ignores.iter().any(|g| g == expected),
            "expected `{expected}` in Foundry auto-ignores: {foundry_ignores:?}"
        );
    }

    // 2. Non-Foundry repo (no `foundry.toml`) with a `lib/` source directory must NOT auto-ignore `lib/**`.
    let non_foundry_repo = TestRepo::non_git();
    non_foundry_repo.write(
        "lib/math.ts",
        "export const add = (a: number, b: number) => a + b;\n",
    );
    let non_foundry_ignores = collect_auto_ignores(non_foundry_repo.root(), &[]);
    assert!(
        !non_foundry_ignores.iter().any(|g| g == "lib/**"),
        "non-Foundry repo must not auto-ignore lib/**: {non_foundry_ignores:?}"
    );

    // 3. BOM-prefixed root `foundry.toml` + nested `packages/protocol/foundry.toml` with
    // `packages/protocol/lib/` and `packages/protocol/dependencies/`.
    let nested_repo = TestRepo::non_git();
    nested_repo
        .write(
            "foundry.toml",
            "\u{feff}[profile.default]\nlibs = [\"./lib\"]\n",
        )
        .write("lib/forge-std/src/Test.sol", "contract Test {}\n")
        .write("src/Root.sol", "contract Root {}\n")
        .write(
            "packages/protocol/foundry.toml",
            "\u{feff}[profile.default]\nlibs = [\"lib\"]\n",
        )
        .write(
            "packages/protocol/lib/solmate/src/ERC20.sol",
            "contract ERC20 {}\n",
        )
        .write(
            "packages/protocol/dependencies/oz-5.0/ERC20.sol",
            "contract OzERC20 {}\n",
        )
        .write("packages/protocol/src/Pool.sol", "contract Pool {}\n");

    let nested_ignores = collect_auto_ignores(nested_repo.root(), &[]);
    for expected in [
        "lib/**",
        "packages/protocol/lib/**",
        "packages/protocol/dependencies/**",
    ] {
        assert!(
            nested_ignores.iter().any(|g| g == expected),
            "expected `{expected}` in BOM + nested Foundry auto-ignores: {nested_ignores:?}"
        );
    }
}

#[test]
fn scan_reports_foundry_symbols_internal_methods_and_colocated_sibling_tests() {
    let repo = TestRepo::new();
    repo.write(
        "foundry.toml",
        "[profile.default]\nsrc = \"src\"\ntest = \"test\"\n",
    )
    .write("remappings.txt", "@core/=src/core/\n")
    .write(
        "src/core/Vault.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

interface IVault {
    function deposit(uint256 amount) external;
}

contract Vault is IVault {
    uint256 internal totalAssets;

    function deposit(uint256 amount) external override {
        _debit(amount);
    }

    function _debit(uint256 amount) internal {
        totalAssets -= amount;
    }

    function _secret() private pure {}
}
"#,
    )
    .write(
        "src/core/Vault.t.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract VaultSiblingTest {
    function test_Debit() public {}
}
"#,
    )
    .write(
        "src/periphery/Router.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "@core/Vault.sol";

contract Router {
    function run(Vault v) external {
        v.deposit(1);
    }
}
"#,
    )
    .write(
        "test/Vault.t.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "@core/Vault.sol";

contract VaultTest {
    function test_Deposit() public {}
}
"#,
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // 1. Default public scan excludes internal helpers and `*.t.sol` test files.
    let scan = engine
        .scan_report(&ScanOptions {
            symbols: true,
            limit: 100,
            ..Default::default()
        })
        .unwrap();

    assert_eq!(
        scan.file_count, 2,
        "production Solidity files only: {scan:?}"
    );
    let symbols: BTreeSet<(&str, &str)> = scan
        .symbols
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|row| (row.file.as_str(), row.symbol.as_str()))
        .collect();

    for expected in [
        ("src/core/Vault.sol", "IVault"),
        ("src/core/Vault.sol", "IVault::deposit"),
        ("src/core/Vault.sol", "Vault"),
        ("src/core/Vault.sol", "Vault::deposit"),
        ("src/periphery/Router.sol", "Router"),
        ("src/periphery/Router.sol", "Router::run"),
    ] {
        assert!(
            symbols.contains(&expected),
            "missing expected scanned symbol {expected:?} in {symbols:?}"
        );
    }
    assert!(
        !symbols.contains(&("src/core/Vault.sol", "Vault::_debit")),
        "internal helper should not appear in public-only scan symbols: {symbols:?}"
    );
    assert!(
        symbols
            .iter()
            .all(|(file, _)| *file != "test/Vault.t.sol" && *file != "src/core/Vault.t.sol"),
        "Foundry test files should be excluded from production scan symbols: {symbols:?}"
    );

    // 2. `--internal` scan includes Solidity `function _debit(uint256 amount) internal`
    // (trailing `internal` keyword with no subsequent modifier).
    let scan_internal = engine
        .scan_report(&ScanOptions {
            symbols: true,
            internal: true,
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    let debit_row = scan_internal
        .symbols
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find(|row| row.file == "src/core/Vault.sol" && row.symbol == "Vault::_debit")
        .expect("Vault::_debit must appear in scan --symbols --internal");
    assert!(
        debit_row.internal,
        "Vault::_debit should be marked internal"
    );

    // 3. `scan_anchors` with `include_internal = true` includes `Vault::_debit` AND discovers
    // co-located sibling `src/core/Vault.t.sol` test file!
    let anchors = engine
        .scan_anchors("src/core/Vault.sol", None, true, 0)
        .unwrap();
    assert!(
        anchors.contains("Vault::_debit"),
        "scan_anchors --internal should include Vault::_debit:\n{anchors}"
    );
    assert!(
        anchors.contains("src/core/Vault.t.sol"),
        "scan_anchors should discover co-located sibling Foundry test src/core/Vault.t.sol:\n{anchors}"
    );
}

#[test]
fn editing_unrelated_function_between_non_adjacent_overloads_does_not_drift_invariant() {
    let mut repo = TestRepo::new();
    let initial_token = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Token {
    address public admin;

    function transfer(address to) external returns (bool) {
        return to != address(0);
    }

    function setAdmin(address nextAdmin) external {
        admin = nextAdmin;
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        return to != address(0) && amount > 0;
    }
}
"#;

    repo.with_kcl_mod("non-adjacent-overloads", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("token") {
    title = "Token"
    statement = "Token contract with non-adjacent transfer overloads."
}

ael.Operation(ref.component("token"), "xfer") {
    title = "Transfer"
    statement = "Transfers tokens."
    preserves = [ref.invariant("solvent")]
}

ael.Operation(ref.component("token"), "admin") {
    title = "Set Admin"
    statement = "Updates contract admin."
}

ael.Invariant("solvent") {
    title = "Solvent"
    category = "safety"
    statement = "Transfers preserve vault solvency."
    scope = [ref.component("token").operation("xfer")]
}

impl.Bind(ref.component("token")) {
    owns = [impl.glob("src/**")]
}

impl.Bind(ref.component("token").operation("xfer")) {
    code = [impl.symbol("Token::transfer", file = "src/Token.sol")]
}

impl.Bind(ref.component("token").operation("admin")) {
    code = [impl.symbol("Token::setAdmin", file = "src/Token.sol")]
}
"#),
        )
        .write("src/Token.sol", initial_token);

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let clean = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(clean.error_count(), 0, "{clean:?}");
    engine.lock().expect("initial lock");
    let base = GitRev::parse(repo.commit("locked non-adjacent overloads")).unwrap();

    // 1. Edit ONLY `setAdmin` (sitting between the two `transfer` overloads).
    // Must NOT trigger `drift/invariant-changed` for `invariant.solvent`!
    repo.write(
        "src/Token.sol",
        &initial_token.replace(
            "admin = nextAdmin;",
            "require(nextAdmin != address(0));\n        admin = nextAdmin;",
        ),
    );
    let admin_diff = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert!(
        admin_diff
            .drift_findings
            .iter()
            .all(|d| d.rule != Rule::DriftInvariantChanged),
        "editing unrelated setAdmin between overloads must NOT trigger DriftInvariantChanged: {admin_diff:?}"
    );

    // 2. Edit the second overload `transfer(address,uint256)` body -> MUST trigger `drift/invariant-changed`.
    repo.write(
        "src/Token.sol",
        &initial_token.replace("amount > 0", "amount > 1"),
    );
    let xfer_diff = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert!(
        xfer_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftInvariantChanged),
        "editing second transfer overload body MUST trigger DriftInvariantChanged: {xfer_diff:?}"
    );
}

#[test]
fn installed_and_ignored_foundry_libs_and_hoisted_monorepo_remappings_still_trigger_external_forbids()
 {
    // 1. Real installed & `[ael] ignore = ["lib/**", "dependencies/**"]` deps in Foundry repo.
    let repo = TestRepo::new();
    repo.spec(
        "kcl.mod",
        r#"[package]
name = "installed-foundry-deps"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }
packs = { path = ".gen/packs" }

[ael]
ignore = ["lib/**", "dependencies/**"]
"#,
    )
    .spec(
        "system.k",
        &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Core contracts."
    forbids = [ref.component("forge_std"), ref.component("oz"), ref.component("solmate")]
}
ael.Component("forge_std") { title = "Forge Std", statement = "Foundry test stdlib.", external = True }
impl.Bind(ref.component("forge_std")) { packages = ["forge-std"] }

ael.Component("oz") { title = "OpenZeppelin", statement = "OpenZeppelin contracts.", external = True }
impl.Bind(ref.component("oz")) { packages = ["@openzeppelin/contracts", "openzeppelin-contracts"] }

ael.Component("solmate") { title = "Solmate", statement = "Solmate via Soldeer.", external = True }
impl.Bind(ref.component("solmate")) { packages = ["solmate-6.0"] }

impl.Bind(ref.component("core")) { owns = [impl.glob("src/core/**")] }
"#),
    )
    .write("foundry.toml", "[profile.default]\nsrc = \"src\"\nlibs = [\"lib\"]\n")
    .write(
        "remappings.txt",
        "@openzeppelin/contracts/=lib/openzeppelin-contracts/contracts/\n@solmate/=dependencies/solmate-6.0/src/\n",
    )
    .write("lib/forge-std/foundry.toml", "[profile.default]\nsrc = \"src\"\n")
    .write("lib/forge-std/src/console2.sol", "library console2 {}\n")
    .write(
        "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol",
        "contract ERC20 {}\n",
    )
    .write("dependencies/solmate-6.0/src/ERC20.sol", "contract SolmateERC20 {}\n")
    .write(
        "src/core/Vault.sol",
        r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;
import "forge-std/console2.sol";
import "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import "../../lib/forge-std/src/console2.sol";
import "@solmate/ERC20.sol";

contract Vault {}
"#,
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        report
            .diagnostics()
            .iter()
            .all(|d| d.rule != Rule::BindUnownedFile),
        "ignored lib/** and dependencies/** must not cause bind/unowned-file: {report:?}"
    );
    let mut forbidden: Vec<(u64, String)> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .map(|d| (d.loc.as_ref().unwrap().line, d.message.clone()))
        .collect();
    forbidden.sort_by_key(|(line, _)| *line);
    assert_eq!(forbidden.len(), 4, "{report:?}");
    assert_eq!(forbidden[0].0, 3);
    assert!(
        forbidden[0].1.contains("component.forge_std"),
        "{:?}",
        forbidden[0]
    );
    assert_eq!(forbidden[1].0, 4);
    assert!(
        forbidden[1].1.contains("component.oz"),
        "{:?}",
        forbidden[1]
    );
    assert_eq!(forbidden[2].0, 5);
    assert!(
        forbidden[2].1.contains("component.forge_std"),
        "{:?}",
        forbidden[2]
    );
    assert_eq!(forbidden[3].0, 6);
    assert!(
        forbidden[3].1.contains("component.solmate"),
        "{:?}",
        forbidden[3]
    );

    // 2. Monorepo hoisted `../../lib/forge-std/src/` and unindexed `modules/v3-core/contracts/`
    // remappings MUST trigger external `forbids` rather than being dropped as broken local files.
    let mono = TestRepo::new();
    mono.with_kcl_mod("hoisted-mono", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("protocol") {
    title = "Protocol"
    statement = "Nested protocol subproject."
    forbids = [ref.component("forge_std"), ref.component("uniswap_v3")]
}
ael.Component("forge_std") { title = "Forge Std", statement = "Forge test stdlib.", external = True }
impl.Bind(ref.component("forge_std")) { packages = ["forge-std"] }

ael.Component("uniswap_v3") { title = "Uniswap V3", statement = "Uniswap V3 core.", external = True }
impl.Bind(ref.component("uniswap_v3")) { packages = ["v3-core"] }

impl.Bind(ref.component("protocol")) { owns = [impl.glob("packages/protocol/src/**")] }
"#),
        )
        .write(
            "packages/protocol/foundry.toml",
            "[profile.default]\nlibs = [\"lib\"]\n",
        )
        .write(
            "packages/protocol/remappings.txt",
            "forge-std/=../../lib/forge-std/src/\n@uni/=modules/v3-core/contracts/\n@oz/=lib/openzeppelin-contracts/contracts/\n",
        )
        .write(
            "packages/protocol/src/Pool.sol",
            r#"pragma solidity ^0.8.24;
import "forge-std/Test.sol";
import "@uni/Pool.sol";
import "@oz/../../forge-std/src/Test.sol";

contract Pool {}
"#,
        );

    let mut mono_engine = Engine::new(EngineConfig::new(mono.root())).unwrap();
    let mono_report = mono_engine.check(&CheckOptions::default()).unwrap();
    let mut mono_forbidden: Vec<(u64, String)> = mono_report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .map(|d| (d.loc.as_ref().unwrap().line, d.message.clone()))
        .collect();
    mono_forbidden.sort_by_key(|(line, _)| *line);
    assert_eq!(mono_forbidden.len(), 3, "{mono_report:?}");
    assert_eq!(mono_forbidden[0].0, 2);
    assert!(
        mono_forbidden[0].1.contains("component.forge_std"),
        "{:?}",
        mono_forbidden[0]
    );
    assert_eq!(mono_forbidden[1].0, 3);
    assert!(
        mono_forbidden[1].1.contains("component.uniswap_v3"),
        "{:?}",
        mono_forbidden[1]
    );
    assert_eq!(mono_forbidden[2].0, 4);
    assert!(
        mono_forbidden[2].1.contains("component.forge_std"),
        "{:?}",
        mono_forbidden[2]
    );
}
