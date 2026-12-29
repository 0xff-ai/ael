use super::*;
use ael_model::Rule;

fn report(topics: &[&str], full: bool) -> ael_engine::DocReport {
    let topics: Vec<_> = topics.iter().map(|topic| (*topic).to_owned()).collect();
    doc_report(&topics, full).expect("doc topics resolve")
}

fn kinds(report: &ael_engine::DocReport) -> Vec<&str> {
    report.sections.iter().map(|s| s.kind.as_str()).collect()
}

fn markdown(topic: &str, full: bool) -> String {
    report(&[topic], full).render_markdown()
}

fn assert_contains_all<'a>(text: &str, needles: impl IntoIterator<Item = &'a str>) {
    for needle in needles {
        assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
    }
}

fn row_slug(line: &str) -> Option<&str> {
    line.strip_prefix("| `")?
        .split_once("` |")
        .map(|(slug, _)| slug)
}

fn rule_slugs() -> Vec<&'static str> {
    Rule::ALL.iter().map(|rule| rule.as_str()).collect()
}

#[test]
fn unknown_topics_are_rejected() {
    for topic in ["skill", " Skill "] {
        let err = doc_report(&[topic.to_owned()], false).expect_err("unknown skill");
        assert!(matches!(&err, EngineError::UnknownTopic(t) if t.eq_ignore_ascii_case("skill")));
    }
    for topic in
        "map contract inspect history scan check diff init hook mcp serve".split_whitespace()
    {
        let err = doc_report(&[topic.to_owned()], false).expect_err("command name");
        assert!(matches!(&err, EngineError::UnknownTopic(t) if t == topic));
    }
    for topic in
        "brownfield create review kcl_mod kclmod manifest schemas ontology".split_whitespace()
    {
        let err = doc_report(&[topic.to_owned()], false).expect_err("removed alias");
        assert!(matches!(err, EngineError::UnknownTopic(_)));
    }
}

#[test]
fn doc_index_and_topic_order_are_stable() {
    let ordered = report(&["rules", "Commands", "kcl.mod"], false);
    assert_eq!(kinds(&ordered), ["rules", "commands", "guide"]);
    assert_eq!(ordered.topics, ["rules", "commands", "kcl.mod"]);

    let report = report(&[], false);
    assert!(report.topics.is_empty());
    assert!(!report.full);
    assert_eq!(report.sections.len(), 1);
    assert_eq!(report.sections[0].kind, "index");
    let md = report.render_markdown();
    assert!(md.len() < 2 * 1024, "index is {} bytes", md.len());
    let topics =
        "overview authoring onboarding workflow commands languages kcl.mod schema ael ael.ref
        ael.impl ael.change packs.security rules spec arch security bind drift lint";
    for topic in topics.split_whitespace() {
        assert!(md.contains(&format!("`{topic}`")), "{topic}");
    }
    assert_contains_all(&md, ["## Handbook", "## Reference", "--full"]);
    assert_contains_all(&md, ["ael skill list", "ael doc authoring"]);
    assert!(md.contains("ael doc Component impl.Bind kcl.mod"));
    assert!(md.contains("ael doc arch/forbidden-dep"));
}

#[test]
fn compact_and_full_schema_and_rule_docs_differ_as_documented() {
    let (schema, schema_full) = (markdown("schema", false), markdown("schema", true));
    assert!(schema.len() < schema_full.len());
    for kind in ["Operation", "State"] {
        let method = kind.to_lowercase();
        assert!(schema.contains(&format!(
            "ref.Component(slug).{method}(slug) -> ael.{kind}Ref"
        )));
    }
    assert_contains_all(&schema, ["Component"]);
    assert!(!schema.contains("| Field | Type | Required |"));
    assert!(schema_full.contains("| Field | Type | Required |"));

    let (rules, rules_full) = (markdown("rules", false), markdown("rules", true));
    assert!(rules.contains("| Rule | Category | Severity | Waivable | Statement |"));
    assert!(rules.contains("`verify/rerun-required`"));
    assert!(!rules.contains("- **Escalate:**"));
    assert!(rules_full.contains("- **Escalate:**"));
    assert!(rules.len() < rules_full.len());
}

#[test]
fn variadic_guides_and_schema_topics_preserve_modes_and_order() {
    let guide = report(&["kcl.mod"], false);
    assert_eq!(guide.sections.len(), 1);
    assert_eq!(guide.sections[0].kind, "guide");
    assert_eq!(guide.sections[0].topic, "kcl.mod");
    assert_contains_all(&guide.render_markdown(), ["[ael]", "even on Windows"]);

    let topics = ["Component", "impl.Bind", "kcl.mod"];
    let compact = report(&topics, false);
    assert_eq!(kinds(&compact), ["schema", "schema", "guide"]);
    let md = compact.render_markdown();
    assert_contains_all(&md, ["Component", "mod.rs"]);
    assert!(md.contains("impl.Bind") || md.contains("`Bind["));
    assert!(!md.contains("**Examples:**"));
    let full = report(&topics, true).render_markdown();
    assert!(full.contains("**Examples:**"));
}

#[test]
fn rule_topics_resolve_categories_slugs_and_errors() {
    let verify = report(&["verify/rerun-required"], false);
    assert_eq!(verify.sections.len(), 1);
    assert_eq!(verify.sections[0].kind, "rules");
    assert_eq!(verify.sections[0].topic, "verify/rerun-required");
    assert!(verify.render_markdown().contains("verify/rerun-required"));
    assert_contains_all(
        &markdown("index", false),
        ["index/manifest-rejected", "index/source-decoded"],
    );
    assert!(markdown("config", false).contains("config/source-root-missing"));
    assert!(markdown("pin", false).contains("pin/needs-update"));
    let bind = report(&["bind"], false);
    assert_eq!(bind.sections[0].kind, "rules");
    assert!(bind.render_markdown().contains("bind/unbound-file"));
    let bind_schema = report(&["Bind"], false);
    assert_eq!(bind_schema.sections[0].kind, "schema");
    assert!(bind_schema.render_markdown().contains("`Bind["));

    let err = doc_report(&["does-not-exist".to_owned()], false).expect_err("unknown topic");
    assert!(matches!(err, EngineError::UnknownTopic(_)));
    assert_eq!(err.code(), "invalid_input");
    assert!(
        err.to_string()
            .contains("run 'ael doc' for available topics")
    );
}

#[test]
fn rule_statements_and_structured_reports_are_consistent() {
    let compact = report(&["rules"], false);
    let compact_md = compact.render_markdown();
    let full_md = report(&["rules"], true).render_markdown();
    assert!(!compact_md.contains("Fires when "));
    assert!(!compact_md.contains("cannot be waived"));
    for rule in Rule::ALL {
        let row = compact_md
            .lines()
            .find(|row| row.starts_with(&format!("| `{rule}` |")))
            .expect("one row for each rule");
        let trigger = rule
            .statement()
            .trim_start_matches("Fires when ")
            .split("; it is ")
            .next()
            .unwrap();
        assert!(row.contains(trigger), "{row}");
        if let Some((_, end)) = rule.statement().split_once("until ") {
            assert!(row.contains(end), "{row}");
        }
        assert!(full_md.contains(rule.statement()));
    }
    assert!(markdown("arch/forbidden-dep", false).contains(Rule::ArchForbiddenDep.statement()));

    let json = serde_json::to_value(&compact).expect("serialize doc report");
    let rules = json["sections"][0]["rules"]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), Rule::ALL.len());
    for (doc, rule) in rules.iter().zip(Rule::ALL) {
        assert_eq!(doc["slug"], rule.as_str());
        assert_eq!(doc["statement"], rule.statement());
    }
    let schema = serde_json::to_value(report(&["schema"], false)).expect("serialize schema");
    assert!(schema["sections"][0].get("rules").is_none());
}

#[test]
fn advisory_topics_render_in_markdown_and_json() {
    let names = "no-transitions isolated-phase missing-file-purpose missing-symbol-purpose
        unverified-entity unconnected-state invariant-without-evidence unresolved-verifier
        sole-file-evidence non-public-code whole-file-tests";
    for name in names.split_whitespace() {
        let slug = format!("vet/{name}");
        assert!(markdown(&slug, false).contains(&slug));
    }
    for (slug, statement) in DepthAdvisory::TABLE {
        assert!(markdown(slug, false).contains(statement));
    }

    let compact = report(&["rules"], false);
    for md in [
        compact.render_markdown(),
        report(&["rules"], true).render_markdown(),
    ] {
        let heading = md
            .find("\n## Modeling advisories\n")
            .expect("advisory heading");
        for (slug, statement) in DepthAdvisory::TABLE {
            let line = format!("- `{slug}`: {statement}");
            assert!(md.find(&line).expect("advisory line") > heading);
        }
    }
    let md = compact.render_markdown();
    let row_slugs = md.lines().filter_map(row_slug).collect::<Vec<_>>();
    assert_eq!(row_slugs, rule_slugs());
    let json = serde_json::to_value(&compact).expect("serialize doc report");
    let advisories = json["sections"][0]["rules"]["advisories"]
        .as_array()
        .unwrap();
    let slugs = advisories.iter().map(|a| a["slug"].as_str().unwrap());
    assert!(slugs.eq([
        "depth/no-transitions",
        "depth/isolated-phase",
        "depth/catchall-component"
    ]));
    assert!(!markdown("drift", false).contains("## Modeling advisories"));
}

#[rstest::rstest]
#[case(
    "schema",
    true,
    "Write `.ael/` as the system is today. Git keeps the history"
)]
#[case("Operation", true, "dense algorithm or numeric kernel")]
#[case("Flow", false, "A `ComponentRef` step is not looked inside")]
#[case("impl.Bind", true, "their lists are joined and duplicates are dropped")]
#[case(
    "impl.Bind",
    false,
    "Component code globs claim repo files; unclaimed files fail `bind/unbound-file`"
)]
#[case(
    "impl.Bind",
    false,
    "A label is looked up only in files that are not ignored"
)]
#[case("impl.Symbol", false, "a bare method name never matches")]
#[case("impl.Symbol", false, "a file another component claims")]
#[case("impl.Label", true, "Changes to comments do not count.")]
#[case(
    "impl.File",
    false,
    "A path or symlink that leaves the repository is rejected."
)]
#[case("security.Label", true, "must have the same value")]
#[case("security.Label", true, "takes in untrusted data when")]
#[case("security.Label", false, "Unset means `\"trusted\"`")]
#[case("security.Label", false, "Unset means `\"internal\"`")]
#[case("security.Label", false, "is protected from untrusted writes")]
#[case("security.Label", false, "`preserves` does not")]
fn doc_topics_preserve_semantic_facts(#[case] topic: &str, #[case] full: bool, #[case] fact: &str) {
    assert!(
        markdown(topic, full).contains(fact),
        "{topic} missing {fact}"
    );
}

#[test]
fn compact_templates_are_deduplicated_and_include_extension_anchors() {
    const TOPICS: [&str; 5] = ["Component", "State", "Operation", "Flow", "impl.Bind"];
    let report = report(&TOPICS, false);
    assert!(!report.full);
    assert_eq!(report.topics.len(), TOPICS.len());
    assert_eq!(kinds(&report), ["schema"; TOPICS.len()]);
    let md = report.render_markdown();
    assert!(!md.contains("# AEL ontology schema reference"));
    assert_contains_all(&md, ["# auto-set:", "# inherits Entity:", "# check:"]);
    assert_contains_all(
        &md,
        [
            "`impl.Glob(glob: str) {purpose?: str}` — ",
            "`impl.Symbol(symbol: str) {purpose?: str}` — ",
        ],
    );
    for needle in ["## Module `ael.arch`", "- `EffectSpec`"] {
        assert_eq!(md.matches(needle).count(), 1, "{needle:?}");
    }
    let err = doc_report(&["bogus-topic".to_owned()], false).expect_err("unknown topic");
    assert!(matches!(err, EngineError::UnknownTopic(ref topic) if topic == "bogus-topic"));
    assert_eq!(err.code(), "invalid_input");
}

#[test]
fn kcl_mod_guide_contains_template_ignores_and_failure_modes() {
    let md = markdown("kcl.mod", false);
    assert_contains_all(&md, ["```toml\n", "[package]", "[dependencies]", "[ael]"]);
    assert_contains_all(
        &md,
        [
            "An unknown pack name fails compilation",
            "adds each of these directories wherever it appears",
            "Enabled packs that contribute file or tool-config auto-ignores:",
        ],
    );
    let data = ael_engine::manifest();
    assert!(md.contains(&format!("```toml\n{}```", data.example)));
    assert!(!md.contains("repository root:"));
    for dir in data.excluded_dirs {
        assert!(md.contains(&format!("`{dir}/`")));
    }
    for dir in data.auto_ignore_dirs {
        assert!(md.contains(&format!("`{dir}/**`")));
    }
    for barrel in data.barrel_entries() {
        assert!(md.contains(&format!("`{barrel}`")), "{barrel}");
    }
    for lang in data.source_root_languages() {
        assert!(md.contains(lang.display_name), "{}", lang.display_name);
    }
    for lang in data.auto_ignore_languages() {
        assert!(md.contains(lang.display_name), "{}", lang.display_name);
    }
}
