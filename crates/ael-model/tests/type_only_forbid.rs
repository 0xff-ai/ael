use ael_model::ComponentForbid;
use serde_json::json;

#[test]
fn annotated_forbid_type_only_mode_roundtrips_without_changing_defaults() {
    let target = json!({"kind": "component", "id": "private"});
    let bare: ComponentForbid = serde_json::from_value(target.clone()).unwrap();
    assert!(!bare.allow_explicit_type_only_imports);
    assert_eq!(serde_json::to_value(bare).unwrap(), target);
    for skip in [false, true] {
        let mut wire = json!({"target": target, "reason": "Preserve package rank"});
        if skip {
            wire["allow_explicit_type_only_imports"] = json!(true);
        }
        let entry: ComponentForbid = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(entry.allow_explicit_type_only_imports, skip);
        assert_eq!(serde_json::to_value(entry).unwrap(), wire);
    }
    assert!(
        serde_json::from_value::<ComponentForbid>(json!({
            "target": target, "allow_explicit_type_only_imports": true
        }))
        .is_err()
    );
}

#[test]
fn changing_type_only_mode_is_visible_and_breaking_in_semantic_diff() {
    use ael_model::{BreakingChange, Entity, Graph};
    let graph = |skip, target: &str| {
        let entities = [
            json!({
                "kind": "component", "id": "caller", "title": "Caller", "statement": "Caller.",
                "forbids": [{"target": {"kind": "component", "id": target},
                    "reason": "Preserve rank", "allow_explicit_type_only_imports": skip}]
            }),
            json!({
                "kind": "component", "id": target, "title": "Target", "statement": "Target."
            }),
        ]
        .into_iter()
        .map(|raw| Entity::from_raw_map(raw.as_object().unwrap().clone()).unwrap())
        .collect();
        Graph::build(entities, vec![])
    };
    for (before, after) in [(false, true), (true, false)] {
        for target in ["private", "internal]x", "internal].reason"] {
            let diff = graph(before, target).diff(&graph(after, target), &[]);
            assert_eq!(diff.breaking_changes.len(), 1, "{diff:?}");
            let expected = format!("forbids[component.{target}].allow_explicit_type_only_imports");
            assert!(
                matches!(
                    &diff.breaking_changes[0],
                    BreakingChange::FieldChanged { field, .. } if field == &expected
                ),
                "{diff:?}"
            );
        }
    }
}

#[test]
fn inherited_overrides_and_target_reparenting_cannot_hide_weakening() {
    use ael_model::{BreakingChange, Entity, Graph};
    let component = |id: &str, parent: Option<&str>, forbids| {
        let mut raw =
            json!({"kind":"component", "id":id,"title":id,"statement":id,"forbids":forbids});
        if let Some(parent) = parent {
            raw["parent"] = json!({"kind":"component","id":parent});
        }
        Entity::from_raw_map(raw.as_object().unwrap().clone()).unwrap()
    };
    let forbid = |target: &str, allow| json!({"target":{"kind":"component","id":target},"reason":"Rank boundary","allow_explicit_type_only_imports":allow});
    for new_child in [false, true] {
        let mut before = vec![
            component("root", None, vec![forbid("target", false)]),
            component("target", None, vec![]),
        ];
        if !new_child {
            before.push(component("child", Some("root"), vec![]));
        }
        let mut after = before.clone();
        after.retain(|entity| entity.key.id.as_str() != "child");
        after.push(component(
            "child",
            Some("root"),
            vec![forbid("target", true)],
        ));
        let before = Graph::build(before, vec![]);
        let after = Graph::build(after, vec![]);
        let diff = before.diff(&after, &[]);
        assert!(
            diff.breaking_changes.iter().any(|change| matches!(
                change,
                BreakingChange::TypeOnlyBoundaryWeakened { key, target }
                    if key.id.as_str() == "child" && target.id.as_str() == "target"
            )),
            "{diff:?}"
        );
    }
    // A target moving from the strict subtree to an exempt subtree also weakens the boundary.
    let base = vec![
        component(
            "caller",
            None,
            vec![forbid("strict", false), forbid("types", true)],
        ),
        component("strict", None, vec![]),
        component("types", None, vec![]),
    ];
    let before = Graph::build(
        [
            base.clone(),
            vec![component("leaf", Some("strict"), vec![])],
        ]
        .concat(),
        vec![],
    );
    let after = Graph::build(
        [base, vec![component("leaf", Some("types"), vec![])]].concat(),
        vec![],
    );
    assert!(!before.diff(&after, &[]).breaking_changes.is_empty());
}
