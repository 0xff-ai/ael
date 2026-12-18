//! Comprehensive integration tests for Solidity (Foundry & Hardhat) AST extraction,
//! label scoping, test classification, and import resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::model::ExternalImport;
use ael_ast::{
    ImportRef, LanguageId, RepoFileKind, SymbolIndex, SymbolKind, classify_repo_path,
    extract_labels, extract_symbols,
};
use ael_testkit::TestRepo;

fn ext(specifier: &str) -> ExternalImport {
    ExternalImport::SolidityImport {
        specifier: specifier.to_owned(),
        resolved_package: None,
    }
}

fn ext_pkg(specifier: &str, resolved_package: &str) -> ExternalImport {
    ExternalImport::SolidityImport {
        specifier: specifier.to_owned(),
        resolved_package: Some(resolved_package.to_owned()),
    }
}

fn resolved_file_targets(index: &SymbolIndex, file: &str) -> Vec<(String, Vec<String>)> {
    index
        .file_imports(file)
        .map(|span| {
            let res = index.resolve_import(span);
            let files: Vec<String> = res.files.into_iter().map(|t| t.file).collect();
            (span.qualified.clone(), files)
        })
        .collect()
}

fn resolved_full(
    index: &SymbolIndex,
    file: &str,
) -> Vec<(String, Vec<String>, Vec<ExternalImport>)> {
    index
        .file_imports(file)
        .map(|span| {
            let res = index.resolve_import(span);
            let files: Vec<String> = res.files.into_iter().map(|t| t.file).collect();
            let external: Vec<ExternalImport> =
                res.external.into_iter().map(|e| e.import).collect();
            (span.qualified.clone(), files, external)
        })
        .collect()
}

#[test]
fn extracts_full_solidity_0_8_syntax_visibility_and_kinds() {
    let source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

type Wad is uint256;

struct GlobalOrder {
    address maker;
    uint256 amount;
}

enum GlobalPhase {
    Open,
    Closed
}

event GlobalInitialized(uint256 version);
error GlobalZeroAmount();

uint256 constant GLOBAL_BPS = 10_000;

function freeClamp(uint256 x) pure returns (uint256) {
    return x;
}

interface IVault {
    struct Position {
        uint256 shares;
    }
    enum Mode {
        Normal,
        Paused
    }
    type BasisPoints is uint16;
    event Deposited(address indexed user, uint256 amount);
    error Unauthorized();
    function deposit(uint256 amount) external;
}

library MathLib {
    function add(uint256 a, uint256 b) internal pure returns (uint256) {
        return a + b;
    }

    function mul(uint256 a, uint256 b) public pure returns (uint256) {
        return a * b;
    }
}

abstract contract BaseVault {
    address public immutable owner;
    uint256 internal totalAssets;
    uint256 private secretNonce;
    uint256 public constant VERSION = 1;
    uint256 private constant INTERNAL_SALT = 42;

    modifier onlyOwner() {
        require(msg.sender == owner);
        _;
    }

    constructor(address initialOwner) {
        owner = initialOwner;
    }

    function hook() internal virtual;
}

contract Vault is BaseVault, IVault {
    struct Snapshot {
        uint256 timestamp;
    }
    enum State {
        Active,
        Frozen
    }
    type ShareAmount is uint256;

    event Withdrawn(address indexed user, uint256 amount);
    error InsufficientShares();

    constructor(address initialOwner) BaseVault(initialOwner) {}

    receive() external payable {}

    fallback() external payable {}

    function deposit(uint256 amount) external override {
        totalAssets += amount;
    }

    function preview(uint256 amount) public pure returns (uint256) {
        return amount;
    }

    function _debit(uint256 amount) internal {
        totalAssets -= amount;
    }

    function _secret() private pure returns (uint256) {
        return 7;
    }

    function hook() internal override {}
}
"#;

    let spans = extract_symbols(Path::new("src/Vault.sol"), source);
    let decls: Vec<_> = spans
        .iter()
        .filter(|s| !s.is_module() && !s.is_import())
        .collect();

    // Ensure no duplicate `(qualified, kind)` spans were emitted.
    let mut by_qualified: BTreeMap<(&str, SymbolKind), (bool, bool)> = BTreeMap::new();
    for s in &decls {
        let prev = by_qualified.insert(
            (s.qualified.as_str(), s.kind()),
            (s.is_public(), s.is_definition()),
        );
        assert!(
            prev.is_none(),
            "unexpected duplicate span for ({}, {:?})",
            s.qualified,
            s.kind()
        );
    }

    let expected: &[(&str, SymbolKind, bool)] = &[
        // Top-level declarations
        ("Wad", SymbolKind::TypeAlias, true),
        ("GlobalOrder", SymbolKind::Struct, true),
        ("GlobalPhase", SymbolKind::Enum, true),
        ("GlobalInitialized", SymbolKind::Const, true),
        ("GlobalZeroAmount", SymbolKind::Const, true),
        ("GLOBAL_BPS", SymbolKind::Const, true),
        ("freeClamp", SymbolKind::Function, true),
        // Interface & nested members
        ("IVault", SymbolKind::Interface, true),
        ("IVault::Position", SymbolKind::Struct, true),
        ("IVault::Mode", SymbolKind::Enum, true),
        ("IVault::BasisPoints", SymbolKind::TypeAlias, true),
        ("IVault::Deposited", SymbolKind::Const, true),
        ("IVault::Unauthorized", SymbolKind::Const, true),
        ("IVault::deposit", SymbolKind::Method, true),
        // Library & methods
        ("MathLib", SymbolKind::Class, true),
        ("MathLib::add", SymbolKind::Method, false),
        ("MathLib::mul", SymbolKind::Method, true),
        // Abstract contract & state variables / modifier / constructor (non-public on abstract) / virtual
        ("BaseVault", SymbolKind::Class, true),
        ("BaseVault::owner", SymbolKind::Static, true),
        ("BaseVault::totalAssets", SymbolKind::Static, false),
        ("BaseVault::secretNonce", SymbolKind::Static, false),
        ("BaseVault::VERSION", SymbolKind::Const, true),
        ("BaseVault::INTERNAL_SALT", SymbolKind::Const, false),
        ("BaseVault::onlyOwner", SymbolKind::Method, false),
        ("BaseVault::constructor", SymbolKind::Method, false),
        ("BaseVault::hook", SymbolKind::Method, false),
        // Concrete contract & members
        ("Vault", SymbolKind::Class, true),
        ("Vault::Snapshot", SymbolKind::Struct, true),
        ("Vault::State", SymbolKind::Enum, true),
        ("Vault::ShareAmount", SymbolKind::TypeAlias, true),
        ("Vault::Withdrawn", SymbolKind::Const, true),
        ("Vault::InsufficientShares", SymbolKind::Const, true),
        ("Vault::constructor", SymbolKind::Method, true),
        ("Vault::receive", SymbolKind::Method, true),
        ("Vault::fallback", SymbolKind::Method, true),
        ("Vault::deposit", SymbolKind::Method, true),
        ("Vault::preview", SymbolKind::Method, true),
        ("Vault::_debit", SymbolKind::Method, false),
        ("Vault::_secret", SymbolKind::Method, false),
        ("Vault::hook", SymbolKind::Method, false),
    ];

    assert_eq!(
        decls.len(),
        expected.len(),
        "extracted declaration count mismatch: {by_qualified:?}"
    );
    for &(qualified, expected_kind, expected_public) in expected {
        let actual = by_qualified
            .get(&(qualified, expected_kind))
            .unwrap_or_else(|| {
                panic!(
                    "missing symbol `{qualified}` ({expected_kind:?}); extracted: {by_qualified:?}"
                )
            });
        assert_eq!(
            *actual,
            (expected_public, true),
            "symbol `{qualified}` mismatch"
        );
    }

    // Verify dot-anchor separator acceptance (`Vault.deposit` aliases `Vault::deposit`).
    let deposit = spans
        .iter()
        .find(|s| s.qualified == "Vault::deposit")
        .expect("Vault::deposit span");
    assert!(deposit.accepts_dot_anchor_separator());
    assert!(deposit.matches_anchor("Vault::deposit"));
    assert!(deposit.matches_anchor("Vault.deposit"));
    assert_eq!(deposit.language(), Some(LanguageId::Solidity));
}

#[test]
fn merges_overloaded_functions_and_events_into_single_span_with_combined_signature_and_hash() {
    let base_source = r#"// SPDX-License-Identifier: MIT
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

    let path = Path::new("src/Token.sol");
    let spans = extract_symbols(path, base_source);
    let transfers: Vec<_> = spans
        .iter()
        .filter(|s| s.qualified == "Token::transfer")
        .collect();
    assert_eq!(
        transfers.len(),
        1,
        "overloaded functions must merge into one span: {transfers:?}"
    );
    let transfer = transfers[0];
    assert_eq!(transfer.kind(), SymbolKind::Method);
    assert!(transfer.is_public());
    assert!(transfer.is_definition());
    assert_eq!(transfer.start_line(), 8);
    assert_eq!(transfer.end_line(), 16);
    let sig = transfer.signature().expect("merged transfer signature");
    assert!(
        sig.contains("function transfer(address to, uint256 amount) external returns (bool)")
            && sig.contains(" | ")
            && sig.contains("function transfer(address to) external returns (bool)"),
        "expected joined overload signatures, got: {sig}"
    );

    let events: Vec<_> = spans
        .iter()
        .filter(|s| s.qualified == "Token::Transfer")
        .collect();
    assert_eq!(
        events.len(),
        1,
        "overloaded events must merge into one span: {events:?}"
    );
    let event = events[0];
    assert_eq!(event.kind(), SymbolKind::Const);
    assert_eq!(event.start_line(), 5);
    assert_eq!(event.end_line(), 6);
    let ev_sig = event.signature().expect("merged event signature");
    assert!(
        ev_sig.contains(" | "),
        "expected joined event signatures: {ev_sig}"
    );

    // Comment/whitespace edit in either overload preserves combined body_hash,
    // while token edit in EITHER overload changes combined body_hash.
    let reformatted = base_source.replace("return true;", "/* comment */\n        return   true;");
    let edited_first = base_source.replace(
        "emit Transfer(msg.sender, to, amount);",
        "emit Transfer(msg.sender, to, amount + 1);",
    );
    let edited_second = base_source.replace("emit Transfer(to, 1);", "emit Transfer(to, 2);");

    let hash_of = |src: &str| {
        extract_symbols(path, src)
            .into_iter()
            .find(|s| s.qualified == "Token::transfer")
            .and_then(|s| s.body_hash().map(str::to_owned))
            .unwrap()
    };

    let base_hash = hash_of(base_source);
    assert_eq!(base_hash, hash_of(&reformatted));
    assert_ne!(base_hash, hash_of(&edited_first));
    assert_ne!(base_hash, hash_of(&edited_second));
    assert_ne!(hash_of(&edited_first), hash_of(&edited_second));

    // Non-adjacent overloads: `member_spans` must track each overload separately so
    // editing an unrelated function sitting between them does NOT intersect `Token::transfer`.
    let non_adjacent = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Token {
    function transfer(address to) external returns (bool) {
        return to != address(0);
    }

    function setAdmin(address nextAdmin) external {
        require(nextAdmin != address(0));
    }

    function transfer(address to, uint256 amount) external returns (bool) {
        return to != address(0) && amount > 0;
    }
}
"#;
    let non_adj_spans = extract_symbols(path, non_adjacent);
    let merged = non_adj_spans
        .iter()
        .find(|s| s.qualified == "Token::transfer")
        .expect("merged Token::transfer");
    let admin = non_adj_spans
        .iter()
        .find(|s| s.qualified == "Token::setAdmin")
        .expect("Token::setAdmin");
    assert_eq!(merged.as_decl().unwrap().member_spans.len(), 2);
    let admin_lines: BTreeSet<usize> = (admin.start_line()..=admin.end_line()).collect();
    assert!(
        !merged.intersects_lines(&admin_lines),
        "editing unrelated setAdmin between overloads must not intersect merged Token::transfer"
    );
    let second_overload_line = BTreeSet::from([14usize]);
    assert!(merged.intersects_lines(&second_overload_line));
}

#[test]
fn ignores_yul_assembly_using_directives_and_locals_while_scoping_assembly_labels() {
    let base_source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

library MathLib {
    function add(uint256 a, uint256 b) internal pure returns (uint256) {
        return a + b;
    }
}

contract Calculator {
    using MathLib for uint256;

    function compute(uint256 x, uint256 y) external pure returns (uint256 result) {
        uint256 localSum = x.add(y);
        (uint256 a, uint256 b) = (localSum, y);
        assembly {
            // @ael-label yul-check
            function yulAdd(lhs, rhs) -> out {
                let tmp := add(lhs, rhs)
                out := tmp
            }
            result := yulAdd(a, b)
        }
    }
}
"#;

    let path = Path::new("src/Calculator.sol");
    let spans = extract_symbols(path, base_source);
    let decl_names: Vec<&str> = spans
        .iter()
        .filter(|s| !s.is_module() && !s.is_import())
        .map(|s| s.qualified.as_str())
        .collect();
    assert_eq!(
        decl_names,
        vec![
            "MathLib",
            "MathLib::add",
            "Calculator",
            "Calculator::compute"
        ],
        "Yul assembly functions/vars, local vars/tuples, and `using ... for` must not be extracted"
    );

    let labels = extract_labels(path, base_source);
    assert_eq!(labels.len(), 1, "{labels:?}");
    assert_eq!(labels[0].tag, "yul-check");
    assert!(
        labels[0].scope_hash.is_some(),
        "label inside Yul assembly must scope to enclosing Solidity function"
    );

    // Changing a token in the enclosing Solidity function changes the assembly label's scope hash.
    let edited = base_source.replace("x.add(y)", "y.add(x)");
    let labels_edited = extract_labels(path, &edited);
    assert_ne!(labels[0].scope_hash, labels_edited[0].scope_hash);
}

#[test]
fn extracts_all_four_solidity_import_syntaxes_with_single_and_double_quotes() {
    let source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "./A.sol";
import './B.sol';
import "./C.sol" as CMod;
import './D.sol' as DMod;
import * as EMod from "./E.sol";
import * as FMod from './F.sol';
import {Alpha, Beta as Gamma} from "./G.sol";
import {Delta as Epsilon} from './H.sol';
"#;

    let spans = extract_symbols(Path::new("src/Importer.sol"), source);
    let imports: Vec<(&str, &ImportRef)> = spans
        .iter()
        .filter(|s| s.is_import())
        .map(|s| (s.qualified.as_str(), s.import_ref().unwrap()))
        .collect();

    let expected = [
        "./A.sol", "./B.sol", "./C.sol", "./D.sol", "./E.sol", "./F.sol", "./G.sol", "./H.sol",
    ];
    assert_eq!(imports.len(), expected.len(), "imports: {imports:?}");
    for ((qual, iref), exp) in imports.iter().zip(expected) {
        assert_eq!(*qual, exp);
        assert_eq!(*iref, &ImportRef::SolidityImport(exp.to_owned()));
        assert_eq!(iref.language_id(), LanguageId::Solidity);
    }
}

#[test]
fn extracts_labels_across_comment_forms_and_hashes_ignore_comments_and_whitespace() {
    let base_source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Vault {
    address public owner;

    constructor(address initialOwner) {
        // @ael-label init-owner
        owner = initialOwner;
    }

    modifier onlyOwner() {
        /// @ael-label guard-owner
        require(msg.sender == owner, "// @ael-label ignored-in-string");
        _;
    }

    receive() external payable {
        /* @ael-label accept-eth */
    }

    fallback() external payable {
        // @ael-label fallback-hit
    }

    function deposit(uint256 amount) external onlyOwner returns (string memory) {
        // @ael-label deposit-entry
        string memory decoy = "/* @ael-label fake-in-literal */";
        uint256 next = amount + 1;
        return decoy;
    }
}
"#;

    let reformatted_source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract Vault {
    address public owner;

    constructor(address initialOwner) {
        // extra comment
        // @ael-label init-owner
        owner   =   initialOwner;
    }

    modifier onlyOwner() {
        /// @ael-label guard-owner
        /* harmless block comment */
        require(msg.sender == owner, "// @ael-label ignored-in-string");
        _;
    }

    receive() external payable {
        /* @ael-label accept-eth */
        // another comment
    }

    fallback() external payable {
        // @ael-label fallback-hit
    }

    function deposit(uint256 amount) external onlyOwner returns (string memory) {
        // @ael-label deposit-entry
        // explanatory note
        string memory decoy = "/* @ael-label fake-in-literal */";
        uint256 next = amount   +   1;
        return decoy;
    }
}
"#;

    let token_edited_source = base_source.replace("amount + 1", "amount + 2");

    let path = Path::new("src/Vault.sol");
    let labels_base = extract_labels(path, base_source);
    let labels_reformatted = extract_labels(path, reformatted_source);
    let labels_edited = extract_labels(path, &token_edited_source);

    let tags: Vec<&str> = labels_base.iter().map(|l| l.tag.as_str()).collect();
    assert_eq!(
        tags,
        vec![
            "init-owner",
            "guard-owner",
            "accept-eth",
            "fallback-hit",
            "deposit-entry",
        ],
        "string literals containing @ael-label must be ignored"
    );

    let scope_map = |labels: &[ael_ast::LabelSpan]| -> BTreeMap<String, Option<String>> {
        labels
            .iter()
            .map(|l| (l.tag.clone(), l.scope_hash.clone()))
            .collect()
    };
    let base_scopes = scope_map(&labels_base);
    let reformatted_scopes = scope_map(&labels_reformatted);
    let edited_scopes = scope_map(&labels_edited);

    for tag in &tags {
        assert!(
            base_scopes[*tag].is_some(),
            "label `{tag}` should be enclosed in a function/constructor/modifier/fallback/receive scope"
        );
    }
    assert_eq!(
        base_scopes, reformatted_scopes,
        "comment and whitespace edits must preserve label scope hashes"
    );
    assert_ne!(
        base_scopes["deposit-entry"], edited_scopes["deposit-entry"],
        "token edit inside deposit() must change deposit-entry scope hash"
    );
    assert_eq!(
        base_scopes["init-owner"], edited_scopes["init-owner"],
        "unrelated constructor scope hash must remain unchanged"
    );

    let body_hash = |src: &str, qualified: &str| {
        extract_symbols(path, src)
            .into_iter()
            .find(|s| s.qualified == qualified)
            .and_then(|s| s.body_hash().map(str::to_owned))
            .unwrap()
    };
    assert_eq!(
        body_hash(base_source, "Vault::deposit"),
        body_hash(reformatted_source, "Vault::deposit")
    );
    assert_ne!(
        body_hash(base_source, "Vault::deposit"),
        body_hash(&token_edited_source, "Vault::deposit")
    );
}

#[test]
fn resolves_relative_imports_and_rejects_escaping_or_absolute_paths() {
    let repo = TestRepo::non_git();
    repo.write("src/core/Math.sol", "library Math {}\n")
        .write("src/shared/Types.sol", "struct Pair { uint256 a; }\n")
        .write(
            "src/core/Vault.sol",
            r#"import "./Math.sol";
import "../shared/Types.sol";
import "./Missing.sol";
import "../../../etc/passwd";
import "/etc/passwd";
"#,
        );

    let index = SymbolIndex::build(repo.root(), &[]);
    let resolved = resolved_full(&index, "src/core/Vault.sol");

    assert_eq!(
        resolved,
        vec![
            (
                "./Math.sol".into(),
                vec!["src/core/Math.sol".into()],
                vec![]
            ),
            (
                "../shared/Types.sol".into(),
                vec!["src/shared/Types.sol".into()],
                vec![],
            ),
            ("./Missing.sol".into(), vec![], vec![]),
            ("../../../etc/passwd".into(), vec![], vec![]),
            ("/etc/passwd".into(), vec![], vec![]),
        ]
    );
}

#[test]
fn normalizes_non_relative_specifiers_to_prevent_forbids_bypass() {
    let repo = TestRepo::non_git();
    repo.write(
        "package.json",
        r#"{"name": "mono", "workspaces": ["packages/*"]}"#,
    )
    .write("packages/core/package.json", r#"{"name": "@acme/core"}"#)
    .write("packages/core/contracts/Vault.sol", "contract Vault {}\n")
    .write("packages/app/package.json", r#"{"name": "@acme/app"}"#)
    .write(
        "packages/app/contracts/Router.sol",
        r#"import "@openzeppelin/contracts/../../hardhat/console.sol";
import "@openzeppelin/./contracts/token/ERC20/ERC20.sol";
import "@openzeppelin//contracts/token/ERC20/ERC20.sol";
import "@acme//core/contracts/Vault.sol";
"#,
    );

    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_full(&index, "packages/app/contracts/Router.sol"),
        vec![
            (
                "@openzeppelin/contracts/../../hardhat/console.sol".into(),
                vec![],
                vec![ext("hardhat/console.sol")],
            ),
            (
                "@openzeppelin/./contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext("@openzeppelin/contracts/token/ERC20/ERC20.sol")],
            ),
            (
                "@openzeppelin//contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext("@openzeppelin/contracts/token/ERC20/ERC20.sol")],
            ),
            (
                "@acme//core/contracts/Vault.sol".into(),
                vec!["packages/core/contracts/Vault.sol".into()],
                vec![],
            ),
        ]
    );
}

#[test]
fn resolves_foundry_remappings_precedence_context_and_edge_cases() {
    let repo = TestRepo::non_git();
    repo.write(
        "foundry.toml",
        r#"[profile.default]
libs = ["lib"]
include_paths = ["extra"]
remappings = [
    "@dep/=lib/from-toml/src/",
    "@dep/sub/=lib/sub-toml/src/",
    "@escape/=../outside/",
    "@sm/=lib/solmate/src",
    "@oz/=lib/openzeppelin-contracts/contracts/",
    "@oz-npm/=node_modules/@openzeppelin/contracts/",
    "@core/=src/core/",
    "solmate/=lib/solmate-fork/src/",
]
"#,
    )
    .write(
        "remappings.txt",
        r#"# Comment line should be ignored
@dep/=lib/from-txt/src/
lib/sub/:@dep/=lib/alt/src/
"#,
    )
    .write("lib/from-toml/src/A.sol", "contract FromToml {}\n")
    .write("lib/from-txt/src/A.sol", "contract FromTxt {}\n")
    .write("lib/sub-toml/src/B.sol", "contract SubToml {}\n")
    .write("lib/alt/src/A.sol", "contract Alt {}\n")
    .write("lib/solmate/src/ERC20.sol", "contract ERC20 {}\n")
    .write("src/Vault.sol", "contract RootVault {}\n")
    .write("extra/src/Vault.sol", "contract ExtraVault {}\n")
    .write(
        "src/App.sol",
        r#"import "@dep/A.sol";
import "@dep/sub/B.sol";
import "@escape/Secret.sol";
import "@sm/ERC20.sol";
import "@oz/token/ERC20/ERC20.sol";
import "@oz-npm/token/ERC20/ERC20.sol";
import "@core/Missing.sol";
import "solmate/ERC20.sol";
import "Nope.sol";
import "src/Missing.sol";
import "src/Vault.sol";
"#,
    )
    .write("lib/sub/Caller.sol", "import \"@dep/A.sol\";\n");

    let index = SymbolIndex::build(repo.root(), &[]);

    assert_eq!(
        resolved_full(&index, "src/App.sol"),
        vec![
            // `remappings.txt` overrides `foundry.toml` for same `(None, "@dep/")`
            (
                "@dep/A.sol".into(),
                vec!["lib/from-txt/src/A.sol".into()],
                vec![],
            ),
            // Longest-prefix `@dep/sub/` wins over `@dep/`
            (
                "@dep/sub/B.sol".into(),
                vec!["lib/sub-toml/src/B.sol".into()],
                vec![],
            ),
            // Target escaping repo root is rejected cleanly
            ("@escape/Secret.sol".into(), vec![], vec![]),
            // Missing trailing `/` on remapping target `@sm/=lib/solmate/src` is normalized
            (
                "@sm/ERC20.sol".into(),
                vec!["lib/solmate/src/ERC20.sol".into()],
                vec![],
            ),
            // Unindexed submodule target under `lib/` carries derived `resolved_package`
            (
                "@oz/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext_pkg(
                    "@oz/token/ERC20/ERC20.sol",
                    "openzeppelin-contracts/contracts/token/ERC20/ERC20.sol",
                )],
            ),
            // Unindexed target under `node_modules/` carries derived npm `resolved_package`
            (
                "@oz-npm/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext_pkg(
                    "@oz-npm/token/ERC20/ERC20.sol",
                    "@openzeppelin/contracts/token/ERC20/ERC20.sol",
                )],
            ),
            // Broken local remapping returns EMPTY (never leaks as ExternalImport)
            ("@core/Missing.sol".into(), vec![], vec![]),
            // Explicit remapping miss (`solmate/=lib/solmate-fork/src/`) NEVER falls through to
            // Step B auto-detect `lib/solmate/src/ERC20.sol`!
            (
                "solmate/ERC20.sol".into(),
                vec![],
                vec![ext_pkg("solmate/ERC20.sol", "solmate-fork/src/ERC20.sol")],
            ),
            // Broken bare filename returns EMPTY
            ("Nope.sol".into(), vec![], vec![]),
            // Broken local `src/` path returns EMPTY
            ("src/Missing.sol".into(), vec![], vec![]),
            // Step C precedence at repo root: `--base-path` (`src/Vault.sol`) beats `include_paths` (`extra/src/Vault.sol`)
            ("src/Vault.sol".into(), vec!["src/Vault.sol".into()], vec![]),
        ]
    );

    // Context-prefixed `lib/sub/:@dep/=lib/alt/src/` wins for `lib/sub/Caller.sol`.
    assert_eq!(
        resolved_file_targets(&index, "lib/sub/Caller.sol"),
        vec![("@dep/A.sol".into(), vec!["lib/alt/src/A.sol".into()])]
    );
}

#[test]
fn resolves_foundry_toml_libs_include_paths_auto_detect_and_malformed_fallback() {
    let repo = TestRepo::non_git();
    repo.write(
        "foundry.toml",
        r#"[profile.default]
libs = ["lib", "vendor_libs"]
include_paths = ["extra"]
auto_detect_remappings = true
"#,
    )
    .write("lib/solmate/src/ERC20.sol", "contract ERC20 {}\n")
    .write("vendor_libs/custom/Helper.sol", "contract Helper {}\n")
    .write("extra/Shared.sol", "contract Shared {}\n")
    .write(
        "src/Vault.sol",
        r#"import "solmate/ERC20.sol";
import "custom/Helper.sol";
import "Shared.sol";
"#,
    );

    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_file_targets(&index, "src/Vault.sol"),
        vec![
            (
                "solmate/ERC20.sol".into(),
                vec!["lib/solmate/src/ERC20.sol".into()],
            ),
            (
                "custom/Helper.sol".into(),
                vec!["vendor_libs/custom/Helper.sol".into()],
            ),
            ("Shared.sol".into(), vec!["extra/Shared.sol".into()]),
        ]
    );

    // auto_detect_remappings = false disables `lib/<dep>/src/...` auto-detection.
    // Package-shaped imports (`solmate/ERC20.sol`, `custom/Helper.sol`) report as external,
    // while bare filename `Shared.sol` returns empty (not a false external).
    repo.write(
        "foundry.toml",
        r#"[profile.default]
libs = ["lib"]
auto_detect_remappings = false
"#,
    );
    let disabled = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_full(&disabled, "src/Vault.sol"),
        vec![
            (
                "solmate/ERC20.sol".into(),
                vec![],
                vec![ext("solmate/ERC20.sol")],
            ),
            (
                "custom/Helper.sol".into(),
                vec![],
                vec![ext("custom/Helper.sol")],
            ),
            ("Shared.sol".into(), vec![], vec![]),
        ]
    );

    // Malformed TOML gracefully falls back to defaults (libs = ["lib"], auto_detect = true).
    repo.write("foundry.toml", "this is [not valid = toml !!!");
    let malformed = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_file_targets(&malformed, "src/Vault.sol")[0],
        (
            "solmate/ERC20.sol".into(),
            vec!["lib/solmate/src/ERC20.sol".into()],
        )
    );
}

#[test]
fn resolves_vendored_lib_foundry_toml_with_root_context_remappings_and_remappings_only_autodetect()
{
    // 1. Vendored `lib/v4-periphery/foundry.toml` stays bound to root project & honors root context remapping.
    let repo = TestRepo::non_git();
    repo.write("foundry.toml", "[profile.default]\nlibs = [\"lib\"]\n")
        .write(
            "remappings.txt",
            "lib/v4-periphery/:@uniswap/v4-core/=lib/v4-core/\n",
        )
        .write(
            "lib/v4-periphery/foundry.toml",
            "[profile.default]\nsrc = \"src\"\n",
        )
        .write(
            "lib/v4-core/src/IPoolManager.sol",
            "interface IPoolManager {}\n",
        )
        .write(
            "lib/v4-periphery/src/Router.sol",
            "import \"@uniswap/v4-core/src/IPoolManager.sol\";\ncontract Router {}\n",
        );

    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_file_targets(&index, "lib/v4-periphery/src/Router.sol"),
        vec![(
            "@uniswap/v4-core/src/IPoolManager.sol".into(),
            vec!["lib/v4-core/src/IPoolManager.sol".into()],
        )]
    );

    // 2. `remappings.txt`-only project (no root `foundry.toml`) still auto-detects `lib/`
    // across `src/`, `contracts/`, and `<dep>/foundry.toml` custom `src`.
    let remappings_only = TestRepo::non_git();
    remappings_only
        .write("remappings.txt", "@local/=src/\n")
        .write("lib/solmate/src/ERC20.sol", "contract ERC20 {}\n")
        .write(
            "lib/openzeppelin-contracts/contracts/ERC20.sol",
            "contract OzERC20 {}\n",
        )
        .write(
            "lib/custom-dep/foundry.toml",
            "[profile.default]\nsrc = \"sources\"\n",
        )
        .write("lib/custom-dep/sources/Foo.sol", "contract Foo {}\n")
        .write(
            "src/Vault.sol",
            r#"import "solmate/ERC20.sol";
import "openzeppelin-contracts/ERC20.sol";
import "custom-dep/Foo.sol";
"#,
        );

    let idx2 = SymbolIndex::build(remappings_only.root(), &[]);
    assert_eq!(
        resolved_file_targets(&idx2, "src/Vault.sol"),
        vec![
            (
                "solmate/ERC20.sol".into(),
                vec!["lib/solmate/src/ERC20.sol".into()],
            ),
            (
                "openzeppelin-contracts/ERC20.sol".into(),
                vec!["lib/openzeppelin-contracts/contracts/ERC20.sol".into()],
            ),
            (
                "custom-dep/Foo.sol".into(),
                vec!["lib/custom-dep/sources/Foo.sol".into()],
            ),
        ]
    );
}

#[test]
fn isolates_nested_foundry_subprojects_to_their_own_directory() {
    let repo = TestRepo::non_git();
    repo.write(
        "foundry.toml",
        "[profile.default]\nremappings = [\"@core/=src/root_core/\"]\n",
    )
    .write("src/root_core/Token.sol", "contract RootToken {}\n")
    .write("src/OnlyAtRoot.sol", "contract OnlyAtRoot {}\n")
    .write("src/RootApp.sol", "import \"@core/Token.sol\";\n")
    .write(
        "packages/protocol/foundry.toml",
        "[profile.default]\nlibs = [\"lib\"]\n",
    )
    .write(
        "packages/protocol/remappings.txt",
        "@core/=src/proto_core/\n",
    )
    .write(
        "packages/protocol/src/proto_core/Token.sol",
        "contract ProtoToken {}\n",
    )
    .write(
        "packages/protocol/lib/solmate/src/Auth.sol",
        "contract Auth {}\n",
    )
    .write(
        "packages/protocol/src/Pool.sol",
        r#"import "@core/Token.sol";
import "solmate/Auth.sol";
import "src/OnlyAtRoot.sol";
"#,
    );

    let index = SymbolIndex::build(repo.root(), &[]);

    assert_eq!(
        resolved_file_targets(&index, "src/RootApp.sol"),
        vec![(
            "@core/Token.sol".into(),
            vec!["src/root_core/Token.sol".into()]
        )]
    );
    assert_eq!(
        resolved_full(&index, "packages/protocol/src/Pool.sol"),
        vec![
            (
                "@core/Token.sol".into(),
                vec!["packages/protocol/src/proto_core/Token.sol".into()],
                vec![],
            ),
            (
                "solmate/Auth.sol".into(),
                vec!["packages/protocol/lib/solmate/src/Auth.sol".into()],
                vec![],
            ),
            // Nested subproject must NOT leak out to repo root `src/OnlyAtRoot.sol`.
            ("src/OnlyAtRoot.sol".into(), vec![], vec![]),
        ]
    );
}

#[test]
fn git_history_and_incremental_manifest_updates_match_cold_rebuild() {
    let mut repo = TestRepo::new();
    repo.write(
        "foundry.toml",
        "[profile.default]\nremappings = [\"@core/=src/v1/\"]\n",
    )
    .write("remappings.txt", "@extra/=src/extra_v1/\n")
    // Stray unrelated `package.json` (no `.sol` files under `docs/`, outside workspaces)
    // must NOT cause `has_same_solidity_config` drift between live `build` and `at_revision`.
    .write("docs/package.json", r#"{"name": "docs-site"}"#)
    .write("src/v1/Vault.sol", "contract VaultV1 {}\n")
    .write("src/v2/Vault.sol", "contract VaultV2 {}\n")
    .write("src/extra_v1/Fee.sol", "contract FeeV1 {}\n")
    .write("src/extra_v2/Fee.sol", "contract FeeV2 {}\n")
    .write(
        "src/App.sol",
        "import \"@core/Vault.sol\";\nimport \"@extra/Fee.sol\";\n",
    );
    let rev1 = repo.commit("v1 foundry config");

    let live_v1 = SymbolIndex::build(repo.root(), &[]);
    let hist_v1 = SymbolIndex::at_revision(repo.root(), &[], &rev1).unwrap();
    assert!(
        live_v1.has_same_solidity_config(&hist_v1),
        "stray docs/package.json must not break live vs at_revision config parity"
    );
    assert_eq!(
        resolved_file_targets(&live_v1, "src/App.sol"),
        resolved_file_targets(&hist_v1, "src/App.sol")
    );
    assert_eq!(
        resolved_file_targets(&hist_v1, "src/App.sol"),
        vec![
            ("@core/Vault.sol".into(), vec!["src/v1/Vault.sol".into()]),
            ("@extra/Fee.sol".into(), vec!["src/extra_v1/Fee.sol".into()]),
        ]
    );

    // Update both manifests on disk & via incremental replace_file.
    let toml_v2 = "[profile.default]\nremappings = [\"@core/=src/v2/\"]\n";
    let remappings_v2 = "@extra/=src/extra_v2/\n";
    repo.write("foundry.toml", toml_v2)
        .write("remappings.txt", remappings_v2);

    let mut incremental = live_v1;
    incremental.replace_file("foundry.toml", toml_v2);
    incremental.replace_file("remappings.txt", remappings_v2);

    let cold_v2 = SymbolIndex::build(repo.root(), &[]);
    assert!(incremental.has_same_solidity_config(&cold_v2));
    assert!(!hist_v1.has_same_solidity_config(&cold_v2));
    assert_eq!(
        resolved_file_targets(&incremental, "src/App.sol"),
        vec![
            ("@core/Vault.sol".into(), vec!["src/v2/Vault.sol".into()]),
            ("@extra/Fee.sol".into(), vec!["src/extra_v2/Fee.sol".into()]),
        ]
    );

    // Remove remappings.txt and foundry.toml incrementally and verify match with cold rebuild.
    repo.remove("remappings.txt");
    incremental.remove_file("remappings.txt");
    let cold_no_txt = SymbolIndex::build(repo.root(), &[]);
    assert!(incremental.has_same_solidity_config(&cold_no_txt));
    assert_eq!(
        resolved_full(&incremental, "src/App.sol"),
        vec![
            (
                "@core/Vault.sol".into(),
                vec!["src/v2/Vault.sol".into()],
                vec![],
            ),
            ("@extra/Fee.sol".into(), vec![], vec![ext("@extra/Fee.sol")],),
        ]
    );

    repo.remove("foundry.toml");
    incremental.remove_file("foundry.toml");
    let cold_no_manifests = SymbolIndex::build(repo.root(), &[]);
    assert!(incremental.has_same_solidity_config(&cold_no_manifests));
    assert_eq!(
        resolved_full(&incremental, "src/App.sol"),
        vec![
            (
                "@core/Vault.sol".into(),
                vec![],
                vec![ext("@core/Vault.sol")]
            ),
            ("@extra/Fee.sol".into(), vec![], vec![ext("@extra/Fee.sol")]),
        ]
    );

    // Historical rev1 index still sees v1 manifests even after worktree removed them.
    let hist_v1_again = SymbolIndex::at_revision(repo.root(), &[], &rev1).unwrap();
    assert_eq!(
        resolved_file_targets(&hist_v1_again, "src/App.sol"),
        vec![
            ("@core/Vault.sol".into(), vec!["src/v1/Vault.sol".into()]),
            ("@extra/Fee.sol".into(), vec!["src/extra_v1/Fee.sol".into()]),
        ]
    );
}

#[test]
fn resolves_hardhat_npm_and_pnpm_workspaces_and_prevents_non_workspace_hijacking() {
    // 1. npm workspaces (`package.json#workspaces`), duplicate rejection, missing subpath suppression.
    let repo = TestRepo::non_git();
    repo.write(
        "package.json",
        r#"{"name": "monorepo", "workspaces": ["packages/*"]}"#,
    )
    .write("packages/core/package.json", r#"{"name": "@acme/core"}"#)
    .write("packages/core/contracts/Vault.sol", "contract Vault {}\n")
    .write("packages/dup-a/package.json", r#"{"name": "@acme/dup"}"#)
    .write("packages/dup-a/contracts/X.sol", "contract XA {}\n")
    .write("packages/dup-b/package.json", r#"{"name": "@acme/dup"}"#)
    .write("packages/dup-b/contracts/X.sol", "contract XB {}\n")
    .write(
        "packages/contracts/package.json",
        r#"{"name": "@acme/contracts"}"#,
    )
    .write(
        "packages/contracts/contracts/Token.sol",
        "contract Token {}\n",
    )
    .write(
        "packages/contracts/contracts/Router.sol",
        r#"import "contracts/Token.sol";
import "@acme/core/contracts/Vault.sol";
import "@acme/core/contracts/Missing.sol";
import "@acme/dup/contracts/X.sol";
import "@openzeppelin/contracts/token/ERC20/ERC20.sol";
import "forge-std/Test.sol";
import "hardhat/console.sol";
"#,
    );

    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_full(&index, "packages/contracts/contracts/Router.sol"),
        vec![
            (
                "contracts/Token.sol".into(),
                vec!["packages/contracts/contracts/Token.sol".into()],
                vec![],
            ),
            (
                "@acme/core/contracts/Vault.sol".into(),
                vec!["packages/core/contracts/Vault.sol".into()],
                vec![],
            ),
            // Known workspace package with missing subpath returns EMPTY (not ExternalImport).
            ("@acme/core/contracts/Missing.sol".into(), vec![], vec![]),
            // Ambiguous duplicate workspace package name does NOT resolve to either copy.
            (
                "@acme/dup/contracts/X.sol".into(),
                vec![],
                vec![ext("@acme/dup/contracts/X.sol")],
            ),
            (
                "@openzeppelin/contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext("@openzeppelin/contracts/token/ERC20/ERC20.sol")],
            ),
            (
                "forge-std/Test.sol".into(),
                vec![],
                vec![ext("forge-std/Test.sol")],
            ),
            (
                "hardhat/console.sol".into(),
                vec![],
                vec![ext("hardhat/console.sol")],
            ),
        ]
    );

    // 2. `pnpm-workspace.yaml` with negative `!packages/ignored` exclusion.
    let pnpm = TestRepo::non_git();
    pnpm.write(
        "pnpm-workspace.yaml",
        "packages:\n  - 'packages/*'\n  - '!packages/ignored'\n",
    )
    .write("packages/core/package.json", r#"{"name": "@acme/core"}"#)
    .write("packages/core/contracts/Vault.sol", "contract Vault {}\n")
    .write(
        "packages/ignored/package.json",
        r#"{"name": "@openzeppelin/contracts"}"#,
    )
    .write(
        "packages/ignored/token/ERC20/ERC20.sol",
        "contract MockERC20 {}\n",
    )
    .write("packages/app/package.json", r#"{"name": "@acme/app"}"#)
    .write(
        "packages/app/contracts/App.sol",
        r#"import "@acme/core/contracts/Vault.sol";
import "@openzeppelin/contracts/token/ERC20/ERC20.sol";
"#,
    );

    let pnpm_index = SymbolIndex::build(pnpm.root(), &[]);
    assert_eq!(
        resolved_full(&pnpm_index, "packages/app/contracts/App.sol"),
        vec![
            (
                "@acme/core/contracts/Vault.sol".into(),
                vec!["packages/core/contracts/Vault.sol".into()],
                vec![],
            ),
            // Excluded `!packages/ignored` must NOT hijack external `@openzeppelin/contracts`.
            (
                "@openzeppelin/contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext("@openzeppelin/contracts/token/ERC20/ERC20.sol")],
            ),
        ]
    );

    // 3. Non-workspace repo with stray `examples/oz-mock/package.json` must NOT hijack external imports.
    let non_ws = TestRepo::non_git();
    non_ws
        .write("package.json", r#"{"name": "plain-hardhat-app"}"#)
        .write(
            "examples/oz-mock/package.json",
            r#"{"name": "@openzeppelin/contracts"}"#,
        )
        .write(
            "examples/oz-mock/token/ERC20/ERC20.sol",
            "contract MockERC20 {}\n",
        )
        .write(
            "contracts/App.sol",
            "import \"@openzeppelin/contracts/token/ERC20/ERC20.sol\";\ncontract App {}\n",
        );

    let non_ws_index = SymbolIndex::build(non_ws.root(), &[]);
    assert_eq!(
        resolved_full(&non_ws_index, "contracts/App.sol"),
        vec![(
            "@openzeppelin/contracts/token/ERC20/ERC20.sol".into(),
            vec![],
            vec![ext("@openzeppelin/contracts/token/ERC20/ERC20.sol")],
        )]
    );
}

#[test]
fn classifies_foundry_test_files_and_detects_test_invariant_fuzz_and_table_methods() {
    assert_eq!(
        classify_repo_path("test/Vault.t.sol"),
        RepoFileKind::Test(LanguageId::Solidity)
    );
    assert_eq!(
        classify_repo_path("src/Vault.t.sol"),
        RepoFileKind::Test(LanguageId::Solidity)
    );
    assert_eq!(
        classify_repo_path("src/Vault.sol"),
        RepoFileKind::Source(LanguageId::Solidity)
    );

    let test_source = r#"// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

contract VaultTest is Test {
    function setUp() public {}
    function test_Deposit() public {}
    function testFuzz_Withdraw(uint256 amount) external {}
    function testFail_ZeroAmount() public {}
    function invariant() external {}
    function invariant_TotalSupply() external {}
    function statefulFuzz_solvency() external {}
    function table_add(uint256 x) public {}
    function testHelper() internal {}
    function testing() public {}
    function _privateTest() private {}
}
"#;

    // 1. Inside `*.t.sol` / `test/**`
    let in_test_file = extract_symbols(Path::new("test/Vault.t.sol"), test_source);
    let test_flags: BTreeMap<&str, bool> = in_test_file
        .iter()
        .filter(|s| s.kind() == SymbolKind::Method)
        .map(|s| (s.name.as_str(), s.is_test()))
        .collect();
    assert_eq!(
        test_flags,
        BTreeMap::from([
            ("setUp", false),
            ("test_Deposit", true),
            ("testFuzz_Withdraw", true),
            ("testFail_ZeroAmount", true),
            ("invariant", true),
            ("invariant_TotalSupply", true),
            ("statefulFuzz_solvency", true),
            ("table_add", true),
            ("testHelper", false),
            ("testing", false),
            ("_privateTest", false),
        ])
    );

    // 2. Inside a non-test path when contract inherits `Test` or ends with `Test`
    let in_src_test_contract = extract_symbols(Path::new("src/Checks.sol"), test_source);
    let contract_flags: BTreeMap<&str, bool> = in_src_test_contract
        .iter()
        .filter(|s| s.kind() == SymbolKind::Method)
        .map(|s| (s.name.as_str(), s.is_test()))
        .collect();
    assert_eq!(contract_flags, test_flags);

    // 3. Regular production contract in `src/Vault.sol` must NOT flag `test_*` methods as tests.
    let prod_source = r#"contract Vault {
    function test_NotATest() public {}
    function invariant_NotATest() external {}
    function statefulFuzz_NotATest() external {}
    function table_NotATest() public {}
}
"#;
    let in_prod = extract_symbols(Path::new("src/Vault.sol"), prod_source);
    for span in in_prod.iter().filter(|s| s.kind() == SymbolKind::Method) {
        assert!(
            !span.is_test(),
            "production contract method {} must not be classified as a test",
            span.qualified
        );
    }
}

#[test]
fn parallel_build_is_deterministic_and_matches_sequential_inserts() {
    let repo = TestRepo::non_git();
    let files = [
        (
            "foundry.toml",
            "[profile.default]\nlibs = [\"lib\"]\nremappings = [\"@core/=src/core/\"]\n",
        ),
        ("remappings.txt", "@math/=src/math/\n"),
        ("lib/solmate/src/ERC20.sol", "contract ERC20 {}\n"),
        (
            "src/math/FixedPoint.sol",
            "library FixedPoint { function mul(uint256 a, uint256 b) internal pure returns (uint256) { return a * b; } }\n",
        ),
        (
            "src/core/Vault.sol",
            "import \"@math/FixedPoint.sol\";\nimport \"solmate/ERC20.sol\";\ncontract Vault { function deposit(uint256 x) external {} }\n",
        ),
        (
            "src/periphery/Router.sol",
            "import \"@core/Vault.sol\";\ncontract Router { function route() external {} }\n",
        ),
    ];
    for (path, content) in files {
        repo.write(path, content);
    }

    let parallel = SymbolIndex::build(repo.root(), &[]);
    let mut sequential = SymbolIndex::default();
    for (path, content) in files {
        sequential.insert(path, content);
    }

    assert!(parallel.has_same_solidity_config(&sequential));
    assert_eq!(parallel.spans(), sequential.spans());
    for file in [
        "src/core/Vault.sol",
        "src/periphery/Router.sol",
        "src/math/FixedPoint.sol",
    ] {
        assert_eq!(
            resolved_full(&parallel, file),
            resolved_full(&sequential, file),
            "resolution mismatch for {file}"
        );
    }
}

#[test]
fn resolves_monorepo_hoisted_remappings_unindexed_modules_direct_dep_paths_and_dot_context() {
    let repo = TestRepo::non_git();
    repo.write(
        "packages/protocol/foundry.toml",
        "[profile.default]\nlibs = [\"./lib\"]\n",
    )
    .write(
        "packages/protocol/remappings.txt",
        r#"// C-style comment should be ignored
# Hash comment should also be ignored
.:forge-std/=../../lib/forge-std/src/
@uni/=modules/v3-core/contracts/
@oz/=lib/openzeppelin-contracts/contracts/
"#,
    )
    .write(
        "packages/protocol/src/Pool.sol",
        r#"import "forge-std/Test.sol";
import "@uni/Pool.sol";
import "@oz/../../forge-std/src/Test.sol";
import "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol";
import "node_modules/@openzeppelin/contracts/token/ERC20/ERC20.sol";
"#,
    );

    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_full(&index, "packages/protocol/src/Pool.sol"),
        vec![
            // Hoisted `../../lib/forge-std/src/` under `.` context resolves as External with `resolved_package`
            (
                "forge-std/Test.sol".into(),
                vec![],
                vec![ext_pkg("forge-std/Test.sol", "forge-std/src/Test.sol")],
            ),
            // Unindexed non-`lib` submodule dir (`modules/v3-core/contracts/`) emits External with stripped container
            (
                "@uni/Pool.sol".into(),
                vec![],
                vec![ext_pkg("@uni/Pool.sol", "v3-core/contracts/Pool.sol")],
            ),
            // Multi-segment remap `@oz/=lib/openzeppelin-contracts/contracts/` + `..` into `lib/forge-std/...`
            (
                "@oz/../../forge-std/src/Test.sol".into(),
                vec![],
                vec![ext("forge-std/src/Test.sol")],
            ),
            // Step E direct `lib/...` specifier derives `resolved_package`
            (
                "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext_pkg(
                    "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol",
                    "openzeppelin-contracts/contracts/token/ERC20/ERC20.sol",
                )],
            ),
            // Step E direct `node_modules/...` specifier derives `resolved_package`
            (
                "node_modules/@openzeppelin/contracts/token/ERC20/ERC20.sol".into(),
                vec![],
                vec![ext_pkg(
                    "node_modules/@openzeppelin/contracts/token/ERC20/ERC20.sol",
                    "@openzeppelin/contracts/token/ERC20/ERC20.sol",
                )],
            ),
        ]
    );

    // `./lib` in `foundry.toml` still enables Step B auto-detection for indexed production files.
    let dot_lib = TestRepo::non_git();
    dot_lib
        .write("foundry.toml", "[profile.default]\nlibs = [\"./lib\"]\n")
        .write("lib/solmate/src/ERC20.sol", "contract ERC20 {}\n")
        .write("src/Vault.sol", "import \"solmate/ERC20.sol\";\n");
    let dot_idx = SymbolIndex::build(dot_lib.root(), &[]);
    assert_eq!(
        resolved_file_targets(&dot_idx, "src/Vault.sol"),
        vec![(
            "solmate/ERC20.sol".into(),
            vec!["lib/solmate/src/ERC20.sol".into()],
        )]
    );

    // Non-Foundry Hardhat repo (no `foundry.toml`, no `remappings.txt`) with `lib/foo/Bar.sol`
    // must NOT trigger Step B auto-remap for `import "foo/Bar.sol"`.
    let non_foundry = TestRepo::non_git();
    non_foundry
        .write("package.json", r#"{"name": "hardhat-only"}"#)
        .write("lib/foo/Bar.sol", "contract Bar {}\n")
        .write("contracts/App.sol", "import \"foo/Bar.sol\";\n");
    let nf_idx = SymbolIndex::build(non_foundry.root(), &[]);
    assert_eq!(
        resolved_full(&nf_idx, "contracts/App.sol"),
        vec![("foo/Bar.sol".into(), vec![], vec![ext("foo/Bar.sol")])]
    );
}
