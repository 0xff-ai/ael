//! Integration tests for live KCL ontology schema documentation extraction, filtering, and
//! Markdown rendering.

use ael_kcl::{FieldRequirement, OntologyReference, SchemaDoc, load_ontology_reference};

fn find_schema<'a>(reference: &'a OntologyReference, module: &str, name: &str) -> &'a SchemaDoc {
    reference
        .modules
        .iter()
        .find(|m| m.module == module)
        .and_then(|m| m.schemas.iter().find(|s| s.name == name))
        .unwrap_or_else(|| panic!("expected schema `{module}.{name}` in ontology reference"))
}

#[test]
fn extracts_all_modules_schemas_fields_checks_and_type_aliases_with_non_empty_docs() {
    let reference = load_ontology_reference();
    assert!(!reference.modules.is_empty());

    // Every module, type alias, schema, and schema field must carry non-empty documentation.
    for module in &reference.modules {
        assert!(
            module.doc.as_deref().is_some_and(|d| !d.trim().is_empty()),
            "module `{}` is missing a docstring",
            module.module
        );
        for alias in &module.type_aliases {
            assert!(
                !alias.definition.trim().is_empty(),
                "type alias `{}.{}` has empty definition",
                module.module,
                alias.name
            );
            assert!(
                alias.doc.as_deref().is_some_and(|d| !d.trim().is_empty()),
                "type alias `{}.{}` is missing a doc comment",
                module.module,
                alias.name
            );
        }
        for func in &module.functions {
            assert!(
                !func.signature.trim().is_empty(),
                "function `{}.{}` has empty signature",
                module.module,
                func.name
            );
            assert!(
                func.doc.as_deref().is_some_and(|d| !d.trim().is_empty()),
                "function `{}.{}` is missing a doc comment",
                module.module,
                func.name
            );
        }
        for schema in &module.schemas {
            assert_eq!(schema.module, module.module);
            assert!(
                schema.doc.as_deref().is_some_and(|d| !d.trim().is_empty()),
                "schema `{}.{}` is missing a docstring",
                module.module,
                schema.name
            );
            assert!(
                !schema.fields.is_empty(),
                "schema `{}.{}` extracted zero fields",
                module.module,
                schema.name
            );
            for field in &schema.fields {
                assert!(
                    !field.ty.trim().is_empty() && field.ty != "any",
                    "field `{}.{}.{}` has unresolved type `{}`",
                    module.module,
                    schema.name,
                    field.name,
                    field.ty
                );
                assert!(
                    field.doc.as_deref().is_some_and(|d| !d.trim().is_empty()),
                    "field `{}.{}.{}` is missing a doc comment",
                    module.module,
                    schema.name,
                    field.name
                );
            }
        }
    }

    // Schema args, non-empty checks, examples, and multi-line lambda summary extract cleanly.
    let use_schema = find_schema(&reference, "ael.arch", "Use");
    assert_eq!(use_schema.args, vec!["comp: ComponentRef"]);
    assert!(!use_schema.checks.is_empty());
    assert!(
        use_schema
            .examples
            .as_deref()
            .is_some_and(|e| e.contains("ael.Use(")),
        "expected ael.Use example in Use docstring"
    );

    let forbid_schema = find_schema(&reference, "ael.arch", "Forbid");
    assert_eq!(forbid_schema.args, vec!["comp: ComponentRef"]);
    assert!(!forbid_schema.checks.is_empty());
    assert!(
        forbid_schema
            .examples
            .as_deref()
            .is_some_and(|e| e.contains("ael.Forbid(")),
        "expected ael.Forbid example in Forbid docstring"
    );

    let step_schema = find_schema(&reference, "ael.behavior", "Step");
    assert_eq!(
        step_schema.args,
        vec!["exec: OperationRef | FlowRef | ComponentRef"]
    );
    assert!(!step_schema.checks.is_empty());
    assert!(
        step_schema
            .examples
            .as_deref()
            .is_some_and(|e| e.contains("ael.Step(")),
        "expected ael.Step example in Step docstring"
    );

    let state_schema = find_schema(&reference, "ael.arch", "State");
    assert_eq!(state_schema.args, vec!["comp: ComponentRef", "slug: str"]);
    assert!(!state_schema.checks.is_empty());

    let security_bind = find_schema(&reference, "packs.security", "Bind");
    assert_eq!(security_bind.args, vec!["ref: ael.Ref"]);
    assert!(!security_bind.checks.is_empty());
    assert!(
        security_bind
            .examples
            .as_deref()
            .is_some_and(|e| !e.trim().is_empty()),
        "expected non-empty examples on packs.security.Bind"
    );

    let comp_ref = find_schema(&reference, "ael.base", "ComponentRef");
    let op_field = comp_ref
        .fields
        .iter()
        .find(|f| f.name == "operation")
        .expect("ComponentRef.operation");
    assert_eq!(op_field.ty, "(str) -> OperationRef");
    assert_eq!(op_field.requirement, FieldRequirement::Auto);
    assert_eq!(
        op_field.default.as_deref(),
        Some("lambda slug: str -> OperationRef { ... }")
    );
    assert!(
        comp_ref.inherited_fields.iter().any(|f| f.from == "Ref"
            && f.field.name == "id"
            && f.field.requirement == FieldRequirement::Required),
        "ComponentRef must inherit required `id` from `Ref`"
    );

    // Top-level helper/constructor lambdas extract from `ael.ref` and `ael.impl`.
    let ref_mod = reference
        .modules
        .iter()
        .find(|m| m.module == "ael.ref")
        .expect("ael.ref module");
    let ref_fns: Vec<&str> = ref_mod.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        ref_fns,
        vec![
            "requirement",
            "constraint",
            "invariant",
            "measure",
            "component",
            "interface",
            "flow",
            "decision",
            "tradeoff",
            "assumption",
        ]
    );
    let comp_fn = ref_mod
        .functions
        .iter()
        .find(|f| f.name == "component")
        .expect("ref.component");
    assert_eq!(comp_fn.signature, "(slug: str) -> ael.ComponentRef");

    let impl_mod = reference
        .modules
        .iter()
        .find(|m| m.module == "ael.impl")
        .expect("ael.impl module");
    let impl_fns: Vec<&str> = impl_mod.functions.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(impl_fns, vec!["glob", "symbol", "file", "label"]);
    let symbol_fn = impl_mod
        .functions
        .iter()
        .find(|f| f.name == "symbol")
        .expect("impl.symbol");
    assert_eq!(
        symbol_fn.signature,
        "(name: str, file: str = \"\", purpose: str = \"\") -> Symbol"
    );

    // Inherited fields and honest FieldRequirement classification on subclasses.
    let comp_schema = find_schema(&reference, "ael.arch", "Component");
    let field_req = |schema: &SchemaDoc, name: &str| {
        schema
            .fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing field `{name}` on `{}`", schema.name))
            .requirement
    };
    assert_eq!(field_req(comp_schema, "id"), FieldRequirement::Auto);
    assert_eq!(field_req(comp_schema, "kind"), FieldRequirement::Auto);
    assert_eq!(
        field_req(comp_schema, "external"),
        FieldRequirement::Defaulted
    );
    assert_eq!(
        field_req(comp_schema, "visibility"),
        FieldRequirement::Defaulted
    );
    assert_eq!(field_req(comp_schema, "parent"), FieldRequirement::Optional);
    let inherited_names: Vec<(&str, &str, FieldRequirement)> = comp_schema
        .inherited_fields
        .iter()
        .map(|f| (f.from.as_str(), f.field.name.as_str(), f.field.requirement))
        .collect();
    assert_eq!(
        inherited_names,
        vec![
            ("Documented", "title", FieldRequirement::Required),
            ("Documented", "statement", FieldRequirement::Required),
            ("Documented", "description", FieldRequirement::Optional),
            ("Documented", "rationale", FieldRequirement::Optional),
            ("Entity", "aliases", FieldRequirement::Optional),
            ("Entity", "subtype", FieldRequirement::Optional),
        ]
    );

    assert_eq!(field_req(state_schema, "component"), FieldRequirement::Auto);
    assert_eq!(field_req(state_schema, "form"), FieldRequirement::Required);
    assert_eq!(
        field_req(state_schema, "persistence"),
        FieldRequirement::Defaulted
    );

    let glob_schema = find_schema(&reference, "ael.impl", "Glob");
    assert_eq!(field_req(glob_schema, "kind"), FieldRequirement::Auto);
    assert_eq!(
        field_req(glob_schema, "pattern"),
        FieldRequirement::Required
    );

    let change_schema = find_schema(&reference, "ael.change", "Change");
    assert_eq!(field_req(change_schema, "id"), FieldRequirement::Auto);
    assert_eq!(
        field_req(change_schema, "base"),
        FieldRequirement::Defaulted
    );
    assert_eq!(
        field_req(change_schema, "deprecates"),
        FieldRequirement::Optional
    );
    assert!(
        change_schema
            .inherited_fields
            .iter()
            .any(|f| f.from == "Documented" && f.field.name == "rationale"),
        "Change must surface inherited `rationale` from `Documented`"
    );
}

#[test]
fn filter_matches_schemas_modules_qualified_names_and_type_aliases() {
    let reference = load_ontology_reference();

    // Schema name (case-insensitive).
    let comp = reference.filter("Component").expect("filter Component");
    assert_eq!(comp.modules.len(), 1);
    assert_eq!(comp.modules[0].module, "ael.arch");
    assert!(comp.modules[0].type_aliases.is_empty());
    assert_eq!(comp.modules[0].schemas.len(), 1);
    assert_eq!(comp.modules[0].schemas[0].name, "Component");
    assert_eq!(reference.filter("component"), Some(comp.clone()));
    assert_eq!(reference.filter("ael.Component"), Some(comp));

    // Pack/module name (`security` and `packs.security`).
    let sec = reference.filter("security").expect("filter security");
    assert_eq!(sec.modules.len(), 1);
    assert_eq!(sec.modules[0].module, "packs.security");
    assert!(!sec.modules[0].type_aliases.is_empty());
    assert!(!sec.modules[0].schemas.is_empty());
    assert_eq!(reference.filter("packs.security"), Some(sec));

    // Qualified `module.Schema` (`security.Bind` and `PACKS.SECURITY.bind`).
    let sec_bind = reference
        .filter("security.Bind")
        .expect("filter security.Bind");
    assert_eq!(sec_bind.modules.len(), 1);
    assert_eq!(sec_bind.modules[0].module, "packs.security");
    assert!(sec_bind.modules[0].type_aliases.is_empty());
    assert_eq!(sec_bind.modules[0].schemas.len(), 1);
    assert_eq!(sec_bind.modules[0].schemas[0].name, "Bind");
    assert_eq!(reference.filter("PACKS.SECURITY.bind"), Some(sec_bind));

    // Unqualified ambiguous schema (`Bind`) matches both `ael.impl` and `packs.security`.
    let both_binds = reference.filter("Bind").expect("filter Bind");
    let bind_modules: Vec<&str> = both_binds
        .modules
        .iter()
        .map(|m| m.module.as_str())
        .collect();
    assert_eq!(bind_modules, vec!["ael.impl", "packs.security"]);

    // Type alias name (`Privilege`).
    let priv_ref = reference.filter("Privilege").expect("filter Privilege");
    assert_eq!(priv_ref.modules.len(), 1);
    assert_eq!(priv_ref.modules[0].module, "packs.security");
    assert_eq!(priv_ref.modules[0].type_aliases.len(), 1);
    assert_eq!(priv_ref.modules[0].type_aliases[0].name, "Privilege");
    assert!(priv_ref.modules[0].schemas.is_empty());

    // Exact case-sensitive PascalCase schema queries prefer the item over same-named lowercase
    // modules (`Change` -> ONLY `ael.change.Change`, `Ref` -> ONLY `ael.base.Ref`).
    let change_schema = reference.filter("Change").expect("filter Change");
    assert_eq!(change_schema.modules.len(), 1);
    assert_eq!(change_schema.modules[0].module, "ael.change");
    let change_names: Vec<&str> = change_schema.modules[0]
        .schemas
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(change_names, vec!["Change"]);

    let ref_schema = reference.filter("Ref").expect("filter Ref");
    assert_eq!(ref_schema.modules.len(), 1);
    assert_eq!(ref_schema.modules[0].module, "ael.base");
    let ref_names: Vec<&str> = ref_schema.modules[0]
        .schemas
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(ref_names, vec!["Ref"]);

    // Lowercase module queries continue expanding their full module.
    let change_mod = reference.filter("change").expect("filter change");
    assert_eq!(change_mod.modules.len(), 1);
    assert_eq!(change_mod.modules[0].module, "ael.change");
    assert!(
        change_mod.modules[0]
            .schemas
            .iter()
            .any(|s| s.name == "Waiver"),
        "lowercase `change` must return full `ael.change` module including Waiver"
    );

    let ref_mod = reference.filter("ref").expect("filter ref");
    assert!(
        ref_mod
            .modules
            .iter()
            .any(|m| m.module == "ael.ref" && m.functions.len() == 10),
        "lowercase `ref` must resolve `ael.ref` module with all 10 constructors"
    );
    let ref_comp = reference
        .filter("ref.component")
        .expect("filter ref.component");
    assert_eq!(ref_comp.modules.len(), 1);
    assert_eq!(ref_comp.modules[0].module, "ael.ref");
    assert_eq!(ref_comp.modules[0].functions.len(), 1);
    assert_eq!(ref_comp.modules[0].functions[0].name, "component");

    let impl_sym = reference.filter("impl.symbol").expect("filter impl.symbol");
    assert_eq!(impl_sym.modules.len(), 1);
    assert_eq!(impl_sym.modules[0].module, "ael.impl");
    assert!(
        impl_sym.modules[0]
            .functions
            .iter()
            .any(|f| f.name == "symbol")
    );
    assert_eq!(
        reference.filter("arch").expect("filter arch").modules[0].module,
        "ael.arch"
    );
    assert_eq!(
        reference.filter("impl").expect("filter impl").modules[0].module,
        "ael.impl"
    );

    // Unknown or empty queries return None.
    assert!(reference.filter("").is_none());
    assert!(reference.filter("   ").is_none());
    assert!(reference.filter("NonExistentSchema").is_none());
    assert!(reference.filter("security.Component").is_none());
    assert!(reference.filter("unknown.Bind").is_none());
}

#[test]
fn render_markdown_is_deterministic_and_free_of_broken_placeholders() {
    let first = load_ontology_reference().render_markdown();
    let second = load_ontology_reference().render_markdown();
    assert_eq!(first, second, "render_markdown() must be deterministic");

    // Must not contain broken/empty table placeholders or missing table descriptions.
    for forbidden in ["|  |", "| `` |"] {
        assert!(
            !first.contains(forbidden),
            "rendered Markdown contains broken placeholder `{forbidden}`"
        );
    }

    // Because every type alias and field in ontology/**/*.k is documented, no table row should end
    // with an empty `—` description cell.
    for line in first.lines() {
        if line.starts_with("| `") {
            assert!(
                !line.ends_with("| — |"),
                "table row is missing a description: {line}"
            );
        }
    }

    // Filtered Markdown should stay focused and clean, including KCL Examples, Functions, and
    // Inherited fields sections.
    let sec_bind_md = load_ontology_reference()
        .filter("security.Bind")
        .expect("security.Bind")
        .render_markdown();
    assert!(sec_bind_md.contains("## Module `packs.security`"));
    assert!(sec_bind_md.contains("**Examples:**"));
    assert!(!sec_bind_md.contains("### Type aliases"));
    assert!(!sec_bind_md.contains("## Module `ael.impl`"));

    let comp_md = load_ontology_reference()
        .filter("Component")
        .expect("Component")
        .render_markdown();
    assert!(comp_md.contains("**Inherited fields:**"));
    assert!(comp_md.contains("| `statement` | `Documented` | `str` | yes |"));
    assert!(comp_md.contains("| `id` | `str` | auto |"));
    assert!(comp_md.contains("| `visibility` | `Visibility` | default |"));

    let ref_md = load_ontology_reference()
        .filter("ael.ref")
        .expect("ael.ref")
        .render_markdown();
    assert!(ref_md.contains("### Functions"));
    assert!(ref_md.contains("| `component` | `(slug: str) -> ael.ComponentRef` |"));
    assert!(
        !ref_md.contains("## Module `ael.base`"),
        "`ael.ref` should return only module `ael.ref`"
    );

    let ael_ref_schema = load_ontology_reference()
        .filter("ael.Ref")
        .expect("ael.Ref");
    assert_eq!(ael_ref_schema.modules.len(), 1);
    assert_eq!(ael_ref_schema.modules[0].module, "ael.base");
    assert_eq!(ael_ref_schema.modules[0].schemas[0].name, "Ref");

    // Schema docs must never carry raw Attributes headers into summary text.
    assert!(!first.contains("Attributes\n----------"));
}

#[test]
fn render_compact_index_is_concise_complete_and_deterministic() {
    let reference = load_ontology_reference();
    let index = reference.render_compact_index();
    let second = reference.render_compact_index();
    assert_eq!(
        index, second,
        "render_compact_index() must be deterministic"
    );
    assert!(
        index.len() < 8_192,
        "compact index must stay under 8 KB, got {} bytes",
        index.len()
    );

    // Must not dump full field tables, inherited field tables, or examples blocks.
    assert!(!index.contains("| Field | Type |"));
    assert!(!index.contains("**Inherited fields:**"));
    assert!(!index.contains("**Examples:**"));

    // Must cover every module, schema, type alias, and helper function (`ref.*`, `impl.*`).
    for module in &reference.modules {
        assert!(
            index.contains(&format!("## `{}`", module.module)),
            "compact index missing module `{}`",
            module.module
        );
        for schema in &module.schemas {
            assert!(
                index.contains(&schema.name),
                "compact index missing schema `{}.{}`",
                module.module,
                schema.name
            );
            for arg in &schema.args {
                assert!(
                    index.contains(arg),
                    "compact index missing constructor arg `{arg}` for `{}.{}`",
                    module.module,
                    schema.name
                );
            }
        }
        for alias in &module.type_aliases {
            assert!(
                index.contains(&format!("`{}`", alias.name)),
                "compact index missing type alias `{}.{}`",
                module.module,
                alias.name
            );
        }
        let leaf = module.module.rsplit('.').next().unwrap_or(&module.module);
        for func in &module.functions {
            assert!(
                index.contains(&format!("{leaf}.{}", func.name)),
                "compact index missing function `{leaf}.{}`",
                func.name
            );
        }
    }
}

#[test]
fn render_compact_index_exposes_declared_fields_from_ontology() {
    let reference = load_ontology_reference();
    let index = reference.render_compact_index();
    for module in &reference.modules {
        for schema in &module.schemas {
            let expected: Vec<&str> = schema
                .fields
                .iter()
                .filter(|f| f.requirement != ael_kcl::FieldRequirement::Auto)
                .map(|f| f.name.as_str())
                .collect();
            if !expected.is_empty() {
                let block = format!("`{{{}}}`", expected.join(", "));
                assert!(
                    index.contains(&block),
                    "compact index missing declared fields `{block}` on `{}.{}`",
                    module.module,
                    schema.name
                );
            }
        }
    }
}

#[test]
fn render_compact_index_exposes_type_alias_definitions_from_ontology() {
    let reference = load_ontology_reference();
    let index = reference.render_compact_index();
    for module in &reference.modules {
        for alias in &module.type_aliases {
            let line = format!("- `{}` = `{}`", alias.name, alias.definition);
            assert!(
                index.contains(&line),
                "compact index missing inline definition `{line}` for `{}.{}`",
                module.module,
                alias.name
            );
        }
    }
}

#[test]
fn compact_templates_print_field_comments_and_point_to_documented() {
    let reference = load_ontology_reference();
    let render = |topic: &str| {
        reference
            .filter(topic)
            .unwrap_or_else(|| panic!("expected `{topic}` in ontology reference"))
            .render_compact_templates(&reference, &mut ael_kcl::CompactTemplateState::default())
    };
    let pointer = "    # how to write title, statement, description: ael doc Documented\n";

    let assumption = render("Assumption");
    let schema = find_schema(&reference, "ael.reasoning", "Assumption");
    for field in schema
        .fields
        .iter()
        .filter(|f| f.requirement != FieldRequirement::Auto)
    {
        let doc = field.doc.as_deref().expect("every field is documented");
        assert!(
            assumption.contains(&format!(" # {doc}\n")),
            "missing comment for `{}`:\n{assumption}",
            field.name
        );
    }
    assert!(assumption.contains(pointer), "{assumption}");
    assert!(render("Change").contains(pointer));
    assert!(!render("Documented").contains(pointer));
}
