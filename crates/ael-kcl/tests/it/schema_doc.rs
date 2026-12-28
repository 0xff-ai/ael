//! Integration tests for KCL ontology schema documentation extraction and rendering.

use ael_kcl::{FieldRequirement, OntologyReference, SchemaDoc, load_ontology_reference};

fn schema<'a>(reference: &'a OntologyReference, module_name: &str, name: &str) -> &'a SchemaDoc {
    module(reference, module_name)
        .schemas
        .iter()
        .find(|item| item.name == name)
        .unwrap()
}

fn has_doc(value: Option<&str>) -> bool {
    value.is_some_and(|doc| !doc.trim().is_empty())
}

fn module<'a>(reference: &'a OntologyReference, name: &str) -> &'a ael_kcl::ModuleDoc {
    reference
        .modules
        .iter()
        .find(|item| item.module == name)
        .unwrap()
}

#[test]
fn extracts_all_modules_schemas_fields_checks_and_type_aliases_with_non_empty_docs() {
    let reference = load_ontology_reference();
    assert!(!reference.modules.is_empty());
    for module in &reference.modules {
        assert!(has_doc(module.doc.as_deref()));
        for alias in &module.type_aliases {
            assert!(!alias.definition.trim().is_empty());
            assert!(has_doc(alias.doc.as_deref()));
        }
        for function in &module.functions {
            assert!(!function.signature.trim().is_empty());
            assert!(has_doc(function.doc.as_deref()));
        }
        for item in &module.schemas {
            assert_eq!(item.module, module.module);
            assert!(has_doc(item.doc.as_deref()));
            // `Regime` and `ael.Bind` are empty by design: a repository declares the fields of the
            // first, and each pack those of its own `Bind`.
            let empty = matches!(
                (item.module.as_str(), item.name.as_str()),
                (_, "Regime") | ("ael.base", "Bind")
            );
            assert_eq!(item.fields.is_empty(), empty, "{}", item.name);
            for field in &item.fields {
                assert!(!field.ty.trim().is_empty() && field.ty != "any");
                assert!(has_doc(field.doc.as_deref()));
            }
        }
    }

    for (module, name, args) in [
        (
            "ael.behavior",
            "Step",
            &["exec: OperationRef | FlowRef | ComponentRef | ExternRef"][..],
        ),
        ("ael.arch", "State", &["_id: str"]),
        ("packs.security", "Bind", &[]),
    ] {
        let item = schema(&reference, module, name);
        assert_eq!(item.args, args, "{name}");
        assert!(!item.checks.is_empty(), "{name}");
        if name == "Step" {
            let example = format!("ael.{name}(");
            assert!(item.examples.as_deref().unwrap().contains(&example));
        }
    }
    let label = schema(&reference, "packs.security", "Bind");
    assert!(has_doc(label.examples.as_deref()));

    let component_ref = schema(&reference, "ael.base", "ComponentRef");
    assert!(component_ref.inherited_fields.iter().any(|item| {
        item.from == "Ref"
            && item.field.name == "id"
            && item.field.requirement == FieldRequirement::Required
    }));

    let functions = &module(&reference, "ael.ref").functions;
    let names = "Requirement Invariant Component Extern Interface State Operation Flow Decision Tradeoff Assumption Phase";
    let actual = functions.iter().map(|f| f.name.as_str());
    assert!(actual.eq(names.split_whitespace()));
    let decision = functions.iter().find(|f| f.name == "Decision").unwrap();
    assert_eq!(decision.signature, "(slug: str) -> ael.DecisionRef");
    assert!(module(&reference, "ael.impl").functions.is_empty());
    for (name, argument) in [
        ("Symbol", "symbol: str"),
        ("Glob", "glob: str"),
        ("File", "file: str"),
        ("Label", "label: str"),
        ("Package", "package: str"),
    ] {
        assert_eq!(schema(&reference, "ael.impl", name).args, [argument]);
    }

    use FieldRequirement::{Auto, Defaulted, Optional, Required};
    let component = schema(&reference, "ael.arch", "Component");
    let external = schema(&reference, "ael.arch", "Extern");
    let state = schema(&reference, "ael.arch", "State");
    let glob = schema(&reference, "ael.impl", "Glob");
    let change = schema(&reference, "ael.change", "Change");
    for (item, name, expected) in [
        (component, "id", Auto),
        (component, "kind", Auto),
        (component, "parent", Optional),
        (external, "kind", Auto),
        (external, "runtime", Optional),
        (state, "owner", Required),
        (state, "guarantees", Required),
        (state, "access", Defaulted),
        (glob, "kind", Auto),
        (glob, "pattern", Auto),
        (glob, "purpose", Optional),
        (change, "id", Auto),
        (change, "base", Defaulted),
        (change, "deprecates", Optional),
    ] {
        let field = item.fields.iter().find(|f| f.name == name).unwrap();
        assert_eq!(field.requirement, expected, "{}.{name}", item.name);
    }
    // The block type of `guarantees` is private: its fields are documented, its name is not.
    let guarantees = state
        .fields
        .iter()
        .find(|f| f.name == "guarantees")
        .unwrap();
    let answers = guarantees
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.requirement));
    assert!(answers.eq([
        ("durability", Required),
        ("isolation", Required),
        ("freshness", Optional),
    ]));
    assert!(guarantees.fields.iter().all(|f| has_doc(f.doc.as_deref())));
    let markdown = reference.render_markdown();
    assert!(markdown.contains("| `guarantees.isolation` | `str` | yes |"));
    assert!(!markdown.contains("_StateGuarantees"));
    assert!(
        !reference
            .render_compact_index()
            .contains("_StateGuarantees")
    );

    let inherited = component
        .inherited_fields
        .iter()
        .map(|f| (f.from.as_str(), f.field.name.as_str(), f.field.requirement));
    assert_eq!(
        inherited.collect::<Vec<_>>(),
        [
            ("Documented", "title", Required),
            ("Documented", "statement", Required),
            ("Documented", "description", Optional),
            ("Documented", "rationale", Optional),
            ("Entity", "subtype", Optional),
            ("Entity", "binds", Optional),
        ]
    );
    assert!(
        change
            .inherited_fields
            .iter()
            .any(|f| f.from == "Documented" && f.field.name == "rationale")
    );
}

/// Splits `(slug: str, purpose: str = Undefined) -> ael.InterfaceRef` into its parameters and result.
fn signature_parts(signature: &str) -> (Vec<&str>, &str) {
    let (parameters, result) = signature.rsplit_once(" -> ").unwrap();
    let parameters = parameters
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap();
    (parameters.split(", ").collect(), result)
}

#[test]
fn every_reference_constructor_mirrors_its_declaration() {
    let reference = load_ontology_reference();
    let schemas: Vec<&SchemaDoc> = reference
        .modules
        .iter()
        .filter(|module| module.source_path.starts_with("schema/ael/"))
        .filter(|module| !["ael.ref", "ael.impl", "ael.change"].contains(&module.module.as_str()))
        .flat_map(|module| &module.schemas)
        .collect();
    // An entity, or anything else with a type for references to it.
    let referable: Vec<&SchemaDoc> = schemas
        .iter()
        .copied()
        .filter(|schema| {
            schema.parent.as_deref() == Some("Entity")
                || schemas
                    .iter()
                    .any(|other| other.name == format!("{}Ref", schema.name))
        })
        .collect();
    let constructors = &module(&reference, "ael.ref").functions;

    let mut expected: Vec<&str> = referable
        .iter()
        .map(|schema| schema.name.as_str())
        .collect();
    let mut actual: Vec<&str> = constructors.iter().map(|f| f.name.as_str()).collect();
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected);
    assert!(actual.contains(&"Extern") && actual.contains(&"Phase"));

    for constructor in constructors {
        let declaration = referable
            .iter()
            .find(|schema| schema.name == constructor.name)
            .unwrap();
        let (parameters, result) = signature_parts(&constructor.signature);
        // A schema whose field is `id` cannot name its parameter `id`, so it takes `_id`.
        let arguments: Vec<&str> = declaration
            .args
            .iter()
            .map(|arg| arg.strip_prefix('_').unwrap_or(arg))
            .collect();
        assert_eq!(
            parameters[..arguments.len()],
            arguments,
            "ref.{} identifies its target like ael.{}",
            constructor.name,
            declaration.name
        );
        assert!(
            parameters[declaration.args.len()..]
                .iter()
                .all(|parameter| parameter.ends_with(" = Undefined")),
            "{}",
            constructor.signature
        );
        assert_eq!(result, format!("ael.{}Ref", constructor.name));
    }
}

#[test]
fn filter_matches_schemas_modules_qualified_names_and_type_aliases() {
    let reference = load_ontology_reference();
    let single = |query: &str| {
        let result = reference.filter(query).unwrap();
        assert_eq!(result.modules.len(), 1, "{query}");
        result.modules.into_iter().next().unwrap()
    };
    // PascalCase selects the schema even when the lowercase spelling names a module.
    for (queries, path, name) in [
        (
            &["Component", "component", "ael.Component", "COMPONENT"][..],
            "ael.arch",
            "Component",
        ),
        (
            &["security.Bind", "PACKS.SECURITY.bind"],
            "packs.security",
            "Bind",
        ),
        (&["Change"], "ael.change", "Change"),
        (&["Ref", "ael.Ref"], "ael.base", "Ref"),
    ] {
        for query in queries {
            let result = single(query);
            assert_eq!(result.module, path);
            assert_eq!(result.schemas.len(), 1);
            assert_eq!(result.schemas[0].name, name);
            assert!(result.type_aliases.is_empty() && result.functions.is_empty());
        }
    }
    for query in ["security", "packs.security"] {
        let pack = single(query);
        assert_eq!(pack.module, "packs.security");
        assert!(pack.schemas.iter().any(|s| s.name == "Bind"));
        assert!(!pack.type_aliases.is_empty());
    }
    let alias = single("Privilege");
    assert_eq!(alias.module, "packs.security");
    assert_eq!(alias.type_aliases.len(), 1);
    assert_eq!(alias.type_aliases[0].name, "Privilege");
    assert!(alias.schemas.is_empty() && alias.functions.is_empty());
    // Each pack has its own `Bind`, on top of the empty one in core.
    let binds = reference.filter("Bind").unwrap();
    let modules: Vec<_> = binds.modules.iter().map(|m| m.module.as_str()).collect();
    assert_eq!(modules, ["ael.base", "ael.impl", "packs.security"]);
    let change = reference.filter("change").unwrap();
    assert!(change.modules[0].schemas.iter().any(|s| s.name == "Waiver"));
    let constructors = reference.filter("ref").unwrap();
    assert_eq!(module(&constructors, "ael.ref").functions.len(), 12);
    for path in ["arch", "impl"] {
        let result = reference.filter(path).unwrap();
        assert_eq!(result.modules[0].module, format!("ael.{path}"));
    }
    let result = reference.filter("ref.Component").unwrap();
    let functions = &result.modules[0].functions;
    assert_eq!(functions.len(), 1);
    assert_eq!(functions[0].name, "Component");
    let symbol = single("impl.Symbol");
    assert_eq!(symbol.schemas.len(), 1);
    assert_eq!(symbol.schemas[0].name, "Symbol");
    for query in [
        "",
        "   ",
        "NonExistentSchema",
        "security.Component",
        "unknown.Bind",
    ] {
        assert!(reference.filter(query).is_none(), "{query}");
    }
}

#[test]
fn render_markdown_is_deterministic_and_free_of_broken_placeholders() {
    let reference = load_ontology_reference();
    let first = reference.render_markdown();
    assert_eq!(first, reference.render_markdown());
    for forbidden in ["|  |", "| `` |"] {
        assert!(!first.contains(forbidden));
    }
    for line in first.lines().filter(|line| line.starts_with("| `")) {
        assert!(!line.ends_with("| — |"));
    }
    let label = reference.filter("security.Bind").unwrap().render_markdown();
    assert!(label.contains("## Module `packs.security`"));
    assert!(label.contains("**Examples:**"));
    assert!(!label.contains("### Type aliases"));
    assert!(!label.contains("## Module `ael.impl`"));
    let component = reference.filter("Component").unwrap().render_markdown();
    for expected in [
        "**Inherited fields:**",
        "| `statement` | `Documented` | `str` | yes |",
        "| `id` | `str` | auto |",
        "| `parent` | `ComponentRef` | no |",
    ] {
        assert!(component.contains(expected));
    }
    let state = reference.filter("State").unwrap().render_markdown();
    assert!(state.contains("| `access` | `StateAccess` | default |"));
    let ref_md = reference.filter("ael.ref").unwrap().render_markdown();
    assert!(ref_md.contains("### Functions"));
    assert!(ref_md.contains("| `Decision` | `(slug: str) -> ael.DecisionRef` |"));
    assert!(!ref_md.contains("## Module `ael.base`"));
    assert!(!first.contains("Attributes\n----------"));
}

#[test]
fn render_compact_index_is_concise_complete_and_deterministic() {
    let reference = load_ontology_reference();
    let index = reference.render_compact_index();
    assert_eq!(index, reference.render_compact_index());
    assert!(index.len() < 8_448);
    for forbidden in ["| Field | Type |", "**Inherited fields:**", "**Examples:**"] {
        assert!(!index.contains(forbidden));
    }
    for module in &reference.modules {
        assert!(index.contains(&format!("## `{}`", module.module)));
        for schema in &module.schemas {
            assert!(index.contains(&schema.name));
            for arg in &schema.args {
                assert!(index.contains(arg));
            }
            let declared = schema
                .fields
                .iter()
                .filter(|item| item.requirement != FieldRequirement::Auto)
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>();
            if !declared.is_empty() {
                assert!(index.contains(&format!("`{{{}}}`", declared.join(", "))));
            }
        }
        for alias in &module.type_aliases {
            assert!(index.contains(&format!("- `{}` = `{}`", alias.name, alias.definition)));
        }
        let leaf = module.module.rsplit('.').next().unwrap_or(&module.module);
        for function in &module.functions {
            assert!(index.contains(&format!("{leaf}.{}", function.name)));
        }
    }
}

#[test]
fn compact_templates_include_field_comments_and_writing_guidance() {
    let reference = load_ontology_reference();
    let render = |topic: &str| {
        reference
            .filter(topic)
            .unwrap()
            .render_compact_templates(&reference, &mut ael_kcl::CompactTemplateState::default())
    };
    let assumption = render("Assumption");
    let assumption_schema = schema(&reference, "ael.reasoning", "Assumption");
    for field in assumption_schema
        .fields
        .iter()
        .filter(|item| item.requirement != FieldRequirement::Auto)
    {
        let doc = field.doc.as_deref().unwrap();
        assert!(assumption.contains(&format!(" # {doc}\n")));
    }
    let guidance = "put mechanism in description";
    assert!(assumption.contains(guidance));
    assert!(render("Change").contains(guidance));
    assert!(!render("Documented").contains(guidance));
    let component = render("Component");
    assert!(component.contains(r#"`ref.Component("x", purpose = "...")`"#));
    assert!(component.contains(r#"`ref.Component("x", per = ref.Decision("y"))`"#));
    assert!(!component.contains(".strip()"));
}
