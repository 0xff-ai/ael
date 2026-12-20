//! Comprehensive integration tests for Solidity (Foundry & Hardhat) AST extraction,
//! label scoping, test classification, and import resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{
    DirSource, IndexConfig, LabelSpan, PinScheme, Registry, RegistryBuilder, RepoFileKind,
    SymbolIndex, SymbolKind, SymbolKind::*, SymbolSpan, resolve::ResolutionIssue,
};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_solidity::register(&mut b);
    b.build()
});

use ael_testkit::TestRepo;

fn extract_symbols(path: &Path, source: &str) -> Vec<SymbolSpan> {
    REGISTRY.extract_symbols(path, source)
}

fn extract_labels(path: &Path, source: &str) -> Vec<LabelSpan> {
    REGISTRY.extract_labels(path, source)
}

fn classify_repo_path(file: &str) -> RepoFileKind {
    REGISTRY.classify_repo_path(file)
}

fn build(repo: &TestRepo) -> SymbolIndex {
    let source = DirSource::new(repo.root());
    let config = IndexConfig::from_exclude_patterns_in(REGISTRY.schema(), &[]).with_languages(
        REGISTRY
            .bind_languages(&["solidity".into()].into())
            .unwrap(),
    );
    SymbolIndex::build_from_source(&source, &config, &REGISTRY, None).unwrap()
}

fn core_workspace() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.write("package.json", r#"{"workspaces":["packages/*"]}"#)
        .write("packages/core/package.json", r#"{"name":"core"}"#);
    repo
}

#[test]
fn claimed_misses_stop_before_workspace_or_external_fallback() {
    let repo = core_workspace();
    repo.write("packages/core/Foo.sol", "contract Foo {}")
        .write(
            "src/A.sol",
            r#"import "core/Foo.sol"; import "core/Missing.sol";"#,
        )
        .write("remappings.txt", "core/=missing/");
    let mut index = build(&repo);
    assert!(
        !SymbolIndex::build_with_registry(
            repo.root(),
            &IndexConfig::new(REGISTRY.schema()),
            &REGISTRY,
        )
        .contains_file("src/A.sol")
    );
    let misses = |index: &SymbolIndex| {
        index
            .file_imports("src/A.sol")
            .filter(|span| {
                let outcome = index.resolve_import_outcome(span);
                outcome.resolution.files.is_empty()
                    && outcome.resolution.external.is_empty()
                    && matches!(
                        outcome.issues.as_slice(),
                        [ResolutionIssue::ClaimedLocalMiss { .. }]
                    )
            })
            .count()
    };
    assert_eq!(misses(&index), 2);
    index.remove_file("remappings.txt");
    assert_eq!(misses(&index), 1);
    let before = index.clone();
    index.replace_file("packages/core/package.json", r#"{"name":"other"}"#);
    let affected = index.routing_affected(&before, &["packages/core/package.json".into()]);
    assert!(affected.contains("src/A.sol"));
    assert_eq!(misses(&index), 0);
}

fn routes(index: &SymbolIndex, file: &str, expected: &[(&str, &str)]) {
    let mut imports = index.file_imports(file);
    for &(request, target) in expected {
        let span = imports.next().unwrap();
        assert_eq!(span.qualified, request);
        let result = index.resolve_import(span);
        let mut actual: Vec<_> = result.files.into_iter().map(|f| f.file).collect();
        for edge in result.external {
            let import = edge.import;
            actual.push(format!("external {}", import.specifier()));
            if let Some(package) = import.resolved_package() {
                actual.push(package.to_owned());
            }
        }
        assert_eq!(actual.join(" "), target, "{request}");
    }
    assert!(imports.next().is_none());
}

fn targets(index: &SymbolIndex, file: &str) -> Vec<String> {
    index.resolve_import_targets(index.file_imports(file).next().unwrap())
}

#[rstest::rstest]
#[case("", "type Wad is uint256; struct Order {address maker;} enum Phase {Open,Closed}
event Init(uint v); error Zero(); uint constant BPS=100; function clamp(uint x) pure returns(uint){return x;}",
&[(TypeAlias,true,"Wad"),(Struct,true,"Order"),(Enum,true,"Phase"),(Const,true,"Init Zero BPS"),(Function,true,"clamp")])]
#[case("I","interface I { struct Position {uint shares;} enum Mode {Normal,Paused}
type Points is uint16; event Deposited(address indexed user); error Unauthorized(); function deposit(uint a) external; }",
&[(Interface,true,"I"),(Struct,true,"I::Position"),(Enum,true,"I::Mode"),(TypeAlias,true,"I::Points"),
(Const,true,"I::Deposited I::Unauthorized"),(Method,true,"I::deposit")])]
#[case("Math","library Math {function add() internal pure {} function mul() public pure {}}",
&[(Class,true,"Math"),(Method,false,"Math::add"),(Method,true,"Math::mul")])]
#[case("Base","abstract contract Base {address public immutable owner; uint internal total; uint private nonce;
uint public constant V=1; uint private constant SALT=42; modifier onlyOwner(){require(msg.sender==owner);_;}
constructor(address a){owner=a;} function hook() internal virtual;}",
&[(Class,true,"Base"),(Static,true,"Base::owner"),(Static,false,"Base::total Base::nonce"),
(Const,true,"Base::V"),(Const,false,"Base::SALT"),(Method,false,"Base::onlyOwner Base::constructor Base::hook")])]
#[case("Vault","contract Vault is Base,I {struct Snapshot {uint timestamp;} enum State{Active,Frozen}
type Shares is uint256; event Withdrawn(address indexed user); error Insufficient();
constructor(address a) Base(a) {} receive() external payable {} fallback() external payable {}
function deposit(uint a) external override {total+=a;} function preview() public pure returns(uint){return 1;}
function debit() internal {} function secret() private pure {} function hook() internal override {}}",
&[(Class,true,"Vault"),(Struct,true,"Vault::Snapshot"),(Enum,true,"Vault::State"),(TypeAlias,true,"Vault::Shares"),
(Const,true,"Vault::Withdrawn Vault::Insufficient"),(Method,true,"Vault::constructor Vault::receive Vault::fallback Vault::deposit Vault::preview"),
(Method,false,"Vault::debit Vault::secret Vault::hook")])]
fn declarations(
    #[case] file: &str,
    #[case] src: &str,
    #[case] groups: &[(SymbolKind, bool, &str)],
) {
    let path = format!("src/{file}Example.sol");
    let spans = extract_symbols(Path::new(&path), src);
    let mut decls = BTreeMap::new();
    for span in spans.iter().filter(|s| !s.is_module() && !s.is_import()) {
        assert_eq!(span.language(), REGISTRY.language_id("solidity"));
        assert!(span.is_definition());
        let value = (span.kind(), span.is_public());
        assert!(decls.insert(span.qualified.as_str(), value).is_none());
    }
    for &(kind, public, names) in groups {
        for name in names.split_whitespace() {
            assert_eq!(decls.remove(name), Some((kind, public)), "{name}");
        }
    }
    assert!(decls.is_empty());
}

#[test]
fn overloads() {
    let path = Path::new("Token.sol");
    let src = "contract Token {
event Transfer(address indexed from,address to,uint amount);
event Transfer(address to,uint amount);
function transfer(address to, uint256 amount) external returns (bool) {
 emit Transfer(msg.sender,to,amount);
 return true;
}
function transfer(address to) external returns (bool) {
 emit Transfer(to,1);
 return true;
}
}";
    let spans = extract_symbols(path, src);
    let find = |name: &str| {
        let mut hits = spans.iter().filter(|s| s.qualified == name);
        let hit = hits.next().unwrap();
        assert!(hits.next().is_none());
        assert!(hit.signature().unwrap().contains(" | "));
        hit
    };
    let event = find("Token::Transfer");
    let method = find("Token::transfer");
    assert_eq!(
        (event.kind(), event.start_line(), event.end_line()),
        (SymbolKind::Const, 2, 3)
    );
    assert_eq!(
        (method.kind(), method.start_line(), method.end_line()),
        (SymbolKind::Method, 4, 11)
    );
    assert!(method.is_public() && method.is_definition());
    for args in ["address to", "address to, uint256 amount"] {
        let header = format!("function transfer({args}) external returns (bool)");
        assert!(method.signature().unwrap().contains(&header));
    }
    let hash = |src: &str| {
        extract_symbols(path, src)
            .into_iter()
            .find(|s| s.qualified == "Token::transfer")
            .unwrap()
            .body_hash()
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        hash(src),
        hash(&src.replace("return true", "/*note*/ return   true"))
    );
    let first = hash(&src.replace("to,amount", "to,amount+1"));
    let second = hash(&src.replace("to,1", "to,2"));
    assert_eq!(BTreeSet::from([hash(src), first, second]).len(), 3);
    let separated = src.replace(
        "function transfer(address to)",
        "function setAdmin() external {}\nfunction transfer(address to)",
    );
    let spans = extract_symbols(path, &separated);
    let merged = spans
        .iter()
        .find(|s| s.qualified == "Token::transfer")
        .unwrap();
    assert_eq!(merged.as_decl().unwrap().parts.len(), 2);
    assert!(!merged.intersects_lines(&[8].into()));
    assert!(merged.intersects_lines(&[10].into()));
}

#[test]
fn callable_scopes() {
    let path = Path::new("Vault.sol");
    let src = r#"library Math { function add(uint x,uint y) internal pure returns(uint){return x+y;} }
contract Vault {
 using Math for uint;
 constructor(){ // @ael-label init
   owner=msg.sender;
 }
 modifier guard(){ /// @ael-label check
   require(msg.sender==owner,"// @ael-label decoy"); _;
 }
 receive() external payable { /* @ael-label receive */ }
 fallback() external payable { // @ael-label fallback
 }
 function deposit(uint x,uint y) external guard {
   // @ael-label entry
   string memory decoy="/* @ael-label fake */";
   uint sum=x.add(y);
   (uint a,uint b)=(sum,y);
   assembly { // @ael-label yul
     function plus(lhs,rhs) -> out { let tmp := add(lhs,rhs) out := tmp }
     result := plus(a,b)
   }
 }
}"#;
    let snapshot = |src: &str| {
        let syms = extract_symbols(path, src);
        let names = syms
            .iter()
            .filter(|s| s.as_decl().is_some())
            .map(|s| s.qualified.as_str());
        let expected = "Math Math::add Vault Vault::constructor Vault::guard Vault::receive \
                        Vault::fallback Vault::deposit";
        assert!(names.eq(expected.split_whitespace()));
        let labels = extract_labels(path, src);
        let tags = labels.iter().map(|l| l.tag.as_str());
        assert!(tags.eq("init check receive fallback entry yul".split_whitespace()));
        let hashes = labels
            .into_iter()
            .map(|l| l.scope_hash.unwrap())
            .collect::<Vec<_>>();
        (syms.last().unwrap().body_hash().unwrap().to_owned(), hashes)
    };
    let before = snapshot(src);
    assert_eq!(
        before,
        snapshot(&src.replace("sum=", "sum /* comment */ = "))
    );
    let after = snapshot(&src.replace("x.add(y)", "y.add(x)"));
    assert_ne!(before.0, after.0);
    assert_eq!(before.1[..4], after.1[..4]);
    assert_ne!(before.1[4], after.1[4]);
    assert_ne!(before.1[5], after.1[5]);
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
    let mut imports = spans.iter().filter(|s| s.is_import());
    let language = REGISTRY.language_id("solidity").unwrap();
    for letter in 'A'..='H' {
        let span = imports.next().unwrap();
        assert_eq!(span.qualified, format!("./{letter}.sol"));
        assert_eq!(span.import_ref().unwrap().language_id(), language);
    }
    assert!(imports.next().is_none());
}

const ACME_CORE: (&str, &str) = ("packages/core/package.json", r#"{"name": "@acme/core"}"#);
const ACME_APP: (&str, &str) = ("packages/app/package.json", r#"{"name": "@acme/app"}"#);
type Rows<'a> = &'a [(&'a str, &'a str)];

fn sol_index(files: Rows, callers: &[(&str, Rows)]) -> SymbolIndex {
    let repo = TestRepo::non_git();
    for &(path, src) in files {
        repo.write(path, src);
    }
    for &(path, rows) in callers {
        let imports = rows
            .iter()
            .map(|(name, _)| format!("import '{name}';"))
            .collect::<String>();
        repo.write(path, &imports);
    }
    build(&repo)
}

#[rstest::rstest]
#[case::relative(&[
    ("src/core/Math.sol", "library Math {}"),
    ("src/shared/Types.sol", "struct Pair { uint a; }"),
], &[
    ("src/core/Vault.sol", &[
        ("./Math.sol", "src/core/Math.sol"),
        ("../shared/Types.sol", "src/shared/Types.sol"),
        ("./Missing.sol", ""),
        ("../../../etc/passwd", ""),
        ("/etc/passwd", ""),
        ("C:/pkg/X.sol", ""),
    ] as Rows),
])]
#[case::normalization(&[
    ("package.json", r#"{"name": "mono", "workspaces": ["packages/*"]}"#),
    ACME_CORE,
    ("packages/core/contracts/Vault.sol", "contract Vault {}"),
    ACME_APP,
], &[
    ("packages/app/contracts/Router.sol", &[
        ("@openzeppelin/contracts/../../hardhat/console.sol", "external hardhat/console.sol"),
        ("@openzeppelin/./contracts/token/ERC20/ERC20.sol", "external @openzeppelin/contracts/token/ERC20/ERC20.sol"),
        ("@openzeppelin//contracts/token/ERC20/ERC20.sol", "external @openzeppelin/contracts/token/ERC20/ERC20.sol"),
        ("@acme//core/contracts/Vault.sol", "packages/core/contracts/Vault.sol"),
    ] as Rows),
])]
#[case::precedence(&[
    ("foundry.toml", r#"[profile.default]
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
]"#),
    ("remappings.txt", r#"# Comment line should be ignored
@dep/=lib/from-txt/src/
lib/sub/:@dep/=lib/alt/src/"#),
    ("lib/from-toml/src/A.sol", "contract FromToml {}"),
    ("lib/from-txt/src/A.sol", "contract FromTxt {}"),
    ("lib/sub-toml/src/B.sol", "contract SubToml {}"),
    ("lib/alt/src/A.sol", "contract Alt {}"),
    ("lib/solmate/src/ERC20.sol", "contract ERC20 {}"),
    ("src/Vault.sol", "contract RootVault {}"),
    ("extra/src/Vault.sol", "contract ExtraVault {}"),
], &[
    ("src/App.sol", &[
        ("@dep/A.sol", "lib/from-txt/src/A.sol"),
        ("@dep/sub/B.sol", "lib/sub-toml/src/B.sol"),
        ("@escape/Secret.sol", ""),
        ("@sm/ERC20.sol", "lib/solmate/src/ERC20.sol"),
        ("@oz/token/ERC20/ERC20.sol", "external @oz/token/ERC20/ERC20.sol openzeppelin-contracts/contracts/token/ERC20/ERC20.sol"),
        ("@oz-npm/token/ERC20/ERC20.sol", "external @oz-npm/token/ERC20/ERC20.sol @openzeppelin/contracts/token/ERC20/ERC20.sol"),
        ("@core/Missing.sol", ""),
        ("solmate/ERC20.sol", "external solmate/ERC20.sol solmate-fork/src/ERC20.sol"),
        ("Nope.sol", ""),
        ("src/Missing.sol", ""),
        ("src/Vault.sol", "src/Vault.sol"),
    ] as Rows),
    ("lib/sub/Caller.sol", &[
        ("@dep/A.sol", "lib/alt/src/A.sol"),
    ] as Rows),
])]
#[case::vendored(&[
    ("foundry.toml", r#"[profile.default]
libs = ["lib"]"#),
    ("remappings.txt", "lib/v4-periphery/:@uniswap/v4-core/=lib/v4-core/"),
    ("lib/v4-periphery/foundry.toml", r#"[profile.default]
src = "src""#),
    ("lib/v4-core/src/IPoolManager.sol", "interface IPoolManager {}"),
], &[
    ("lib/v4-periphery/src/Router.sol", &[
        ("@uniswap/v4-core/src/IPoolManager.sol", "lib/v4-core/src/IPoolManager.sol"),
    ] as Rows),
])]
#[case::remappings_only(&[
    ("remappings.txt", "@local/=src/"),
    ("lib/solmate/src/ERC20.sol", "contract ERC20 {}"),
    ("lib/openzeppelin-contracts/contracts/ERC20.sol", "contract OzERC20 {}"),
    ("lib/custom-dep/foundry.toml", r#"[profile.default]
src = "sources""#),
    ("lib/custom-dep/sources/Foo.sol", "contract Foo {}"),
], &[
    ("src/Vault.sol", &[
        ("solmate/ERC20.sol", "lib/solmate/src/ERC20.sol"),
        ("openzeppelin-contracts/ERC20.sol", "lib/openzeppelin-contracts/contracts/ERC20.sol"),
        ("custom-dep/Foo.sol", "lib/custom-dep/sources/Foo.sol"),
    ] as Rows),
])]
#[case::nested(&[
    ("foundry.toml", r#"[profile.default]
remappings = ["@core/=src/root_core/"]"#),
    ("src/root_core/Token.sol", "contract RootToken {}"),
    ("src/OnlyAtRoot.sol", "contract OnlyAtRoot {}"),
    ("packages/protocol/foundry.toml", r#"[profile.default]
libs = ["lib"]"#),
    ("packages/protocol/remappings.txt", "@core/=src/proto_core/"),
    ("packages/protocol/src/proto_core/Token.sol", "contract ProtoToken {}"),
    ("packages/protocol/lib/solmate/src/Auth.sol", "contract Auth {}"),
], &[
    ("src/RootApp.sol", &[
        ("@core/Token.sol", "src/root_core/Token.sol"),
    ] as Rows),
    ("packages/protocol/src/Pool.sol", &[
        ("@core/Token.sol", "packages/protocol/src/proto_core/Token.sol"),
        ("solmate/Auth.sol", "packages/protocol/lib/solmate/src/Auth.sol"),
        ("src/OnlyAtRoot.sol", ""),
    ] as Rows),
])]
#[case::npm(&[
    ("package.json", r#"{"name": "monorepo", "workspaces": ["packages/*"]}"#),
    ACME_CORE,
    ("packages/core/contracts/Vault.sol", "contract Vault {}"),
    ("packages/dup-a/package.json", r#"{"name": "@acme/dup"}"#),
    ("packages/dup-a/contracts/X.sol", "contract XA {}"),
    ("packages/dup-b/package.json", r#"{"name": "@acme/dup"}"#),
    ("packages/dup-b/contracts/X.sol", "contract XB {}"),
    ("packages/contracts/package.json", r#"{"name": "@acme/contracts"}"#),
    ("packages/contracts/contracts/Token.sol", "contract Token {}"),
], &[
    ("packages/contracts/contracts/Router.sol", &[
        ("contracts/Token.sol", "packages/contracts/contracts/Token.sol"),
        ("@acme/core/contracts/Vault.sol", "packages/core/contracts/Vault.sol"),
        ("@acme/core/contracts/Missing.sol", ""),
        ("@acme/dup/contracts/X.sol", ""),
        ("@openzeppelin/contracts/token/ERC20/ERC20.sol", "external @openzeppelin/contracts/token/ERC20/ERC20.sol"),
        ("forge-std/Test.sol", "external forge-std/Test.sol"),
        ("hardhat/console.sol", "external hardhat/console.sol"),
    ] as Rows),
])]
#[case::pnpm(&[
    ("pnpm-workspace.yaml", r#"packages:
  - 'packages/*'
  - '!packages/ignored'"#),
    ACME_CORE,
    ("packages/core/contracts/Vault.sol", "contract Vault {}"),
    ("packages/ignored/package.json", r#"{"name": "@openzeppelin/contracts"}"#),
    ("packages/ignored/token/ERC20/ERC20.sol", "contract MockERC20 {}"),
    ACME_APP,
], &[
    ("packages/app/contracts/App.sol", &[
        ("@acme/core/contracts/Vault.sol", "packages/core/contracts/Vault.sol"),
        ("@openzeppelin/contracts/token/ERC20/ERC20.sol", "external @openzeppelin/contracts/token/ERC20/ERC20.sol"),
    ] as Rows),
])]
#[case::non_workspace(&[
    ("package.json", r#"{"name": "plain-hardhat-app"}"#),
    ("examples/oz-mock/package.json", r#"{"name": "@openzeppelin/contracts"}"#),
    ("examples/oz-mock/token/ERC20/ERC20.sol", "contract MockERC20 {}"),
], &[
    ("contracts/App.sol", &[
        ("@openzeppelin/contracts/token/ERC20/ERC20.sol", "external @openzeppelin/contracts/token/ERC20/ERC20.sol"),
    ] as Rows),
])]
#[case::hoisted(&[
    ("packages/protocol/foundry.toml", r#"[profile.default]
libs = ["./lib"]"#),
    ("packages/protocol/remappings.txt", r#"// C-style comment should be ignored
# Hash comment should also be ignored
.:forge-std/=../../lib/forge-std/src/
@uni/=modules/v3-core/contracts/
@oz/=lib/openzeppelin-contracts/contracts/"#),
], &[
    ("packages/protocol/src/Pool.sol", &[
        ("forge-std/Test.sol", "external forge-std/Test.sol forge-std/src/Test.sol"),
        ("@uni/Pool.sol", "external @uni/Pool.sol v3-core/contracts/Pool.sol"),
        ("@oz/../../forge-std/src/Test.sol", "external forge-std/src/Test.sol"),
        ("lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol", "external lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol openzeppelin-contracts/contracts/token/ERC20/ERC20.sol"),
        ("node_modules/@openzeppelin/contracts/token/ERC20/ERC20.sol", "external node_modules/@openzeppelin/contracts/token/ERC20/ERC20.sol @openzeppelin/contracts/token/ERC20/ERC20.sol"),
    ] as Rows),
])]
#[case::dot_library(&[
    ("foundry.toml", r#"[profile.default]
libs = ["./lib"]"#),
    ("lib/solmate/src/ERC20.sol", "contract ERC20 {}"),
], &[
    ("src/Vault.sol", &[
        ("solmate/ERC20.sol", "lib/solmate/src/ERC20.sol"),
    ] as Rows),
])]
#[case::hardhat(&[
    ("package.json", r#"{"name": "hardhat-only"}"#),
    ("lib/foo/Bar.sol", "contract Bar {}"),
], &[
    ("contracts/App.sol", &[
        ("foo/Bar.sol", "external foo/Bar.sol"),
    ] as Rows),
])]
fn project_imports(#[case] files: Rows<'_>, #[case] callers: &[(&str, Rows<'_>)]) {
    let index = sol_index(files, callers);
    for &(path, rows) in callers {
        routes(&index, path, rows);
    }
}

#[rstest::rstest]
#[case("libs=['lib','vendor_libs']\ninclude_paths=['extra']\nauto_detect_remappings=true",
    ["lib/solmate/src/ERC20.sol","vendor_libs/custom/Helper.sol","extra/Shared.sol"])]
#[case("libs=['lib']\nauto_detect_remappings=false",["external solmate/ERC20.sol","external custom/Helper.sol",""])]
fn autodetection(#[case] profile: &str, #[case] expected: [&str; 3]) {
    let repo = TestRepo::non_git();
    let app = "src/Vault.sol";
    let requests = ["solmate/ERC20.sol", "custom/Helper.sol", "Shared.sol"];
    let imports = requests.map(|r| format!("import '{r}';")).join("\n");
    repo.write(app, &imports)
        .write("foundry.toml", &format!("[profile.default]\n{profile}"));
    for path in [
        "lib/solmate/src/ERC20.sol",
        "vendor_libs/custom/Helper.sol",
        "extra/Shared.sol",
    ] {
        repo.write(path, "contract X {}");
    }
    let rows = requests.into_iter().zip(expected).collect::<Vec<_>>();
    routes(&build(&repo), app, &rows);
    repo.write("foundry.toml", "[broken");
    assert_unresolved(&build(&repo), app);
}

#[test]
fn manifest_snapshots() {
    let repo = TestRepo::non_git();
    let app = "src/App.sol";
    let toml = "foundry.toml";
    let txt = "remappings.txt";
    let profile = "[profile.default]\nremappings=['@core/=src/v1/']";
    let mapping = "@extra/=src/extra_v1/";
    repo.write(toml, profile)
        .write(txt, mapping)
        .write("docs/package.json", r#"{"name":"docs"}"#);
    repo.write(app, "import '@core/Vault.sol'; import '@extra/Fee.sol';");
    for v in [1, 2] {
        repo.write(&format!("src/v{v}/Vault.sol"), "contract Vault {}");
        repo.write(&format!("src/extra_v{v}/Fee.sol"), "contract Fee {}");
    }
    let original = build(&repo);
    let mut live = original.clone();
    let check = |i: &SymbolIndex, core, fee| {
        routes(
            i,
            app,
            &[("@core/Vault.sol", core), ("@extra/Fee.sol", fee)],
        )
    };
    check(&original, "src/v1/Vault.sol", "src/extra_v1/Fee.sol");
    for (file, src) in [(toml, profile), (txt, mapping)] {
        let next = src.replace("v1", "v2");
        repo.write(file, &next);
        live.replace_file(file, &next);
    }
    assert!(!live.same_state(&original));
    assert!(live.same_state(&build(&repo)));
    check(&live, "src/v2/Vault.sol", "src/extra_v2/Fee.sol");
    for (file, core) in [
        (txt, "src/v2/Vault.sol"),
        (toml, "external @core/Vault.sol"),
    ] {
        repo.remove(file);
        live.remove_file(file);
        assert!(live.same_state(&build(&repo)));
        check(&live, core, "external @extra/Fee.sol");
    }
    check(&original, "src/v1/Vault.sol", "src/extra_v1/Fee.sol");
}

#[rstest::rstest]
#[case("test/Vault.t.sol", "VaultTest is Test", true)]
#[case("src/Vault.t.sol", "VaultTest is Test", true)]
#[case("src/Checks.sol", "VaultTest is Test", false)]
#[case("src/Vault.sol", "Vault", false)]
fn test_methods(#[case] file: &str, #[case] contract: &str, #[case] test: bool) {
    let id = REGISTRY.language_id("solidity").unwrap();
    assert_eq!(
        classify_repo_path(file),
        if test {
            RepoFileKind::Test(id)
        } else {
            RepoFileKind::Source(id)
        }
    );
    for (visibility, names, expected) in [
        ("public", "test_Deposit testFail_ZeroAmount table_add", true),
        (
            "external",
            "testFuzz_Withdraw invariant invariant_TotalSupply statefulFuzz_solvency",
            true,
        ),
        ("public", "setUp testing", false),
        ("internal", "testHelper", false),
        ("private", "_privateTest", false),
    ] {
        for name in names.split_whitespace() {
            let src = format!("contract {contract} {{ function {name}() {visibility} {{}} }}");
            let spans = extract_symbols(Path::new(file), &src);
            let method = spans
                .iter()
                .find(|s| s.kind() == SymbolKind::Method)
                .unwrap();
            assert_eq!(method.is_test(), expected && contract != "Vault", "{name}");
        }
    }
}

fn assert_unresolved(index: &SymbolIndex, caller: &str) {
    let span = index.file_imports(caller).next().unwrap();
    let outcome = index.resolve_import_outcome(span);
    assert!(outcome.resolution.files.is_empty(), "{caller}: {outcome:?}");
    assert!(
        outcome.resolution.external.is_empty(),
        "{caller}: {outcome:?}"
    );
    assert!(matches!(
        outcome.issues.as_slice(),
        [ResolutionIssue::Unresolved { .. }]
    ));
}

#[test]
fn rejected_foundry_roots_do_not_inherit_or_export_bare_requests() {
    let repo = TestRepo::non_git();
    repo.write("remappings.txt", "dep/=src/")
        .write("src/X.sol", "contract X {}")
        .write("bad/foundry.toml", "[profile")
        .write("bad/A.sol", r#"import "dep/X.sol";"#)
        .write("nested/A.sol", r#"import "dep/X.sol";"#)
        .write("good/remappings.txt", "\u{feff}dep/=local/")
        .write("good/local/X.sol", "contract Local {}")
        .write("good/A.sol", r#"import "dep/X.sol";"#);
    std::fs::write(repo.path("nested/remappings.txt"), [0xff]).unwrap();
    let index = build(&repo);
    assert_unresolved(&index, "bad/A.sol");
    assert_unresolved(&index, "nested/A.sol");
    assert_eq!(targets(&index, "good/A.sol"), ["good/local/X.sol"]);
}

#[test]
fn rejected_workspace_metadata_blocks_speculative_external_edges() {
    let repo = core_workspace();
    let caller = "app/A.sol";
    repo.write("packages/core/X.sol", "contract X {}")
        .write("other/package.json", "{")
        .write(caller, r#"import "core/X.sol";"#);
    let initial = build(&repo);
    let targets = |index: &SymbolIndex| targets(index, caller);
    assert_eq!(targets(&initial), ["packages/core/X.sol"]);
    for path in ["package.json", "packages/core/package.json"] {
        let mut index = initial.clone();
        index.replace_file(path, "{");
        assert_unresolved(&index, caller);
        let affected = index.routing_affected(&initial, &[path.into()]);
        assert!(affected.contains(caller));
        index.replace_file(path, &std::fs::read_to_string(repo.path(path)).unwrap());
        assert_eq!(targets(&index), targets(&initial));
    }
    let mut index = initial;
    index.remove_file("packages/core/package.json");
    index.replace_file("app/package.json", "{");
    assert_unresolved(&index, caller);
    index.remove_file("app/package.json");
    routes(&index, caller, &[("core/X.sol", "external core/X.sol")]);
}

#[test]
fn workspace_exclusion_and_provider_changes_match_cold_routing() {
    let repo = core_workspace();
    let caller = "src/A.sol";
    let target = "packages/core/X.sol";
    let pnpm = "pnpm-workspace.yaml";
    repo.write(caller, r#"import "core/X.sol";"#);
    let mut index = build(&repo);
    let outcome = |index: &SymbolIndex| {
        index.resolve_import_outcome(index.file_imports(caller).next().unwrap())
    };
    for (path, body) in [
        (target, Some("contract X {}")),
        (pnpm, Some("packages:\n  - '!packages/core'\n")),
        (pnpm, None),
        (target, None),
        (target, Some("contract X {}")),
    ] {
        let before = index.clone();
        if let Some(source) = body {
            repo.write(path, source);
            index.replace_file(path, source);
        } else {
            repo.remove(path);
            index.remove_file(path);
        }
        let cold = build(&repo);
        assert_ne!(outcome(&before), outcome(&cold), "{path}");
        assert_eq!(outcome(&index), outcome(&cold), "{path}");
        let affected = index.routing_affected(&before, &[path.into()]);
        assert!(affected.contains(caller));
    }
}

#[test]
fn labels_cover_the_whole_solidity_callable() {
    for header in [
        "constructor()",
        "modifier guard()",
        "receive() external payable",
        "fallback() external",
    ] {
        let hash = |value| {
            let source = format!(
                "contract C {{ uint x; {header} {{ // @ael-label guarded\nx = 1; x = {value}; }} }}"
            );
            extract_labels(Path::new("C.sol"), &source)
                .remove(0)
                .scope_hash
                .unwrap()
        };
        assert_ne!(hash(2), hash(3), "{header}");
    }
}

#[test]
fn both_pin_schemes_cover_each_overload_header_only() {
    let source = "contract C { function f(uint x) external {} function f(bool x) external {} }";
    for scheme in [PinScheme::Legacy, PinScheme::Contract] {
        let hash = |text: &str| {
            extract_symbols(Path::new("C.sol"), text)
                .into_iter()
                .find(|s| s.qualified == "C::f")
                .unwrap()
                .signature_hash_for_scheme(scheme)
                .unwrap()
                .to_owned()
        };
        assert_ne!(hash(source), hash(&source.replace("uint", "address")));
        assert_ne!(hash(source), hash(&source.replace("bool", "address")));
        assert_eq!(hash(source), hash(&source.replace("{}", "{ revert(); }")));
    }
}

#[test]
fn nested_library_prefixes_preserve_external_package_boundaries() {
    let repo = TestRepo::non_git();
    repo.write(
        "app/foundry.toml",
        "[profile.default]\nlibs = ['third/sol']",
    )
    .write("app/third/sol/other/X.sol", "contract X {}")
    .write(
        "app/A.sol",
        r#"import "third/sol/org/X.sol"; import "node_modules/a/node_modules/@scope/b/X.sol";"#,
    );
    let index = build(&repo);
    let mut imports = index.file_imports("app/A.sol");
    for (original, package) in [("third/sol/org", "org"), ("node_modules/a", "@scope/b")] {
        let result = index.resolve_import(imports.next().unwrap());
        let edge = &result.external[0].import;
        assert!(edge.matches_declared(original));
        assert!(edge.matches_declared(package));
        assert!(!edge.matches_declared(&format!("{package}x")));
    }
}

#[test]
fn rejected_vendored_profile_cannot_prove_an_external_package() {
    let repo = TestRepo::non_git();
    repo.write("foundry.toml", "[profile.default]")
        .write("lib/dep/foundry.toml", "[profile")
        .write("src/A.sol", r#"import "dep/X.sol";"#);
    assert_unresolved(&build(&repo), "src/A.sol");
}

#[test]
fn body_and_label_hashes_include_literal_contents() {
    let hashes = |literal: &str| {
        let path = Path::new("C.sol");
        let source = format!(
            "contract C {{ function verify() external {{ // @ael-label value\nconsume({literal}); }} }}"
        );
        let spans = extract_symbols(path, &source);
        let method = spans.iter().find(|s| s.qualified == "C::verify").unwrap();
        let label = extract_labels(path, &source).remove(0);
        (
            method.body_hash().unwrap().to_owned(),
            label.scope_hash.unwrap(),
        )
    };
    for (before, after) in [
        (r#""a b""#, r#""a  b""#),
        (r#"unicode"é""#, r#"unicode"ê""#),
        (r#"hex"ab""#, r#"hex"ac""#),
        ("1 ether", "2 ether"),
    ] {
        let old = hashes(before);
        let new = hashes(after);
        assert_ne!(old.0, new.0, "{before}");
        assert_ne!(old.1, new.1, "{before}");
    }
    assert_eq!(hashes("1 ether"), hashes("1   ether"));
}

#[test]
fn vendored_manifests_do_not_change_context_precedence() {
    let repo = TestRepo::non_git();
    repo.write(
        "foundry.toml",
        r#"[profile.default]
remappings = ["dependencies/d/:lib/=src/", "lib/sub/=wrong/"]
"#,
    )
    .write("remappings.txt", "lib/sub/=also-wrong/")
    .write(
        "dependencies/d/foundry.toml",
        "[profile.default]\nremappings = ['lib/=wrong/']",
    )
    .write("dependencies/d/A.sol", r#"import "lib/sub/X.sol";"#)
    .write("src/sub/X.sol", "contract X {}");
    let index = build(&repo);
    assert_eq!(targets(&index, "dependencies/d/A.sol"), ["src/sub/X.sol"]);
}

#[test]
fn malformed_foundry_manifest_reports_issue() {
    let index = REGISTRY.test_index(&[("foundry.toml", "[profile.default]\nlibs=5")]);
    assert!(index.manifest_issues().any(|i| i.path == "foundry.toml"));
}

#[test]
fn foundry_workspace_units_track_nested_projects_with_sources() {
    let mut index = REGISTRY.test_index(&[("foundry.toml", "[profile.default]")]);
    for dir in ["member", "other"] {
        index.insert(&format!("{dir}/foundry.toml"), "[profile.default]");
    }
    index.insert("member/Token.sol", "contract Token {}");
    let mut roots: Vec<_> = index
        .build_units()
        .into_iter()
        .map(|u| u.root.to_string())
        .collect();
    roots.sort();
    assert_eq!(roots, ["", "member"]);
}
