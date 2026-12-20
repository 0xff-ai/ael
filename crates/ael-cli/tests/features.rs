use std::process::Command;

#[test]
fn features_with_and_without_workspace() {
    let repo = ael_testkit::TestRepo::new();
    let root = repo.root();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(root)
            .env("AEL_NO_DAEMON", "1")
            .env_remove("AEL_BASE")
            .args(args)
            .output()
            .unwrap()
    };
    let check_catalog = |security: bool| {
        let md = run(&["features"]);
        assert!(md.status.success(), "{md:?}");
        assert!(String::from_utf8(md.stdout).unwrap().contains(&format!(
            "pack:security | pack | stable | false | {security}"
        )));
        let json = run(&["features", "--json"]);
        assert!(json.status.success(), "{json:?}");
        let rows: Vec<serde_json::Value> = serde_json::from_slice(&json.stdout).unwrap();
        for id in [
            "lang:c",
            "lang:go",
            "lang:python",
            "lang:rust",
            "lang:typescript",
        ] {
            let language = rows.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(language["default_enabled"], true);
            assert_eq!(language["enabled"], true);
        }
        let java = rows.iter().find(|r| r["id"] == "lang:java").unwrap();
        assert_eq!(java["maturity"], "experimental");
        assert_eq!(java["default_enabled"], false);
        let sol = rows.iter().find(|r| r["id"] == "lang:solidity").unwrap();
        assert_eq!(sol["maturity"], "experimental");
        assert_eq!(sol["default_enabled"], false);
        let cs = rows.iter().find(|r| r["id"] == "lang:csharp").unwrap();
        assert_eq!(cs["maturity"], "experimental");
        assert_eq!(cs["default_enabled"], false);
        let gd = rows.iter().find(|r| r["id"] == "lang:gdscript").unwrap();
        assert_eq!(gd["maturity"], "experimental");
        assert_eq!(gd["default_enabled"], false);
        let luau = rows.iter().find(|r| r["id"] == "lang:luau").unwrap();
        assert_eq!(luau["maturity"], "experimental");
        assert_eq!(luau["default_enabled"], false);
        let cuda = rows.iter().find(|r| r["id"] == "lang:cuda").unwrap();
        assert_eq!(cuda["maturity"], "experimental");
        assert_eq!(cuda["default_enabled"], false);
        let elixir = rows.iter().find(|r| r["id"] == "lang:elixir").unwrap();
        assert_eq!(elixir["maturity"], "experimental");
        assert_eq!(elixir["default_enabled"], false);
        assert_eq!(rows.last().unwrap()["id"], "pack:security");
        assert_eq!(rows.last().unwrap()["enabled"], security);
    };
    check_catalog(false);
    repo.with_kcl_mod("demo", &["security"]);
    let manifest = root.join(".ael/kcl.mod");
    let config = std::fs::read_to_string(&manifest).unwrap();
    let set_gates = |gates: &[&str]| {
        std::fs::write(&manifest, format!("{config}experimental = {gates:?}\n")).unwrap()
    };
    set_gates(&["lang:rust"]);
    check_catalog(true);
    repo.write(".ael/main.k", "x = 1\n");
    check_catalog(true);
    for gate in ["lang:unknown", "pack:unknown"] {
        set_gates(&[gate]);
        for command in ["features", "map", "check"] {
            let result = run(&[command]);
            assert!(!result.status.success());
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(gate),
                "{result:?}"
            );
        }
    }
}
