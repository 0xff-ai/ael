//! Mermaid flowcharts of the component architecture.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ael_model::{AgentDiagnostic, ComponentSpec, EdgeRel, Entity, EntityKey, Graph, Rule};

/// Controls the components and dependency edges in an architecture flowchart.
#[derive(Debug, Clone, Default)]
pub struct MermaidOptions {
    /// Restrict the diagram to this component, its ancestors, and its direct dependency neighbors.
    pub focus: Option<EntityKey>,
    /// Findings from the current check whose component endpoints should be highlighted.
    pub violations: Vec<AgentDiagnostic>,
}

/// Render a deterministic Mermaid flowchart of the graph's component architecture.
#[must_use]
pub fn render_architecture_mermaid(graph: &Graph, opts: &MermaidOptions) -> String {
    let components = visible_components(graph, opts.focus.as_ref());
    let mut out = String::from("flowchart LR\n");
    write_components(&mut out, &components);

    let mut edge_count = 0;
    for node in components.values() {
        let mut uses = BTreeMap::<_, BTreeSet<_>>::new();
        for entry in &node.spec.uses {
            let target = entry.key();
            if components.contains_key(&target) {
                uses.entry(target)
                    .or_default()
                    .extend(entry.via.iter().map(|interface| interface.key().id));
            }
        }
        for (target, interfaces) in uses {
            let src = &node.id;
            let dst = &components[&target].id;
            if interfaces.is_empty() {
                writeln!(out, "  cmp_{src} --> cmp_{dst}").unwrap();
            } else {
                let label = interfaces
                    .iter()
                    .map(|id| escape_label(id.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(out, "  cmp_{src} -->|\"via {label}\"| cmp_{dst}").unwrap();
            }
            edge_count += 1;
        }
    }

    let first_forbid = edge_count;
    for node in components.values() {
        let targets: BTreeSet<_> = node.spec.forbids.iter().map(|entry| entry.key()).collect();
        for target in targets {
            if let Some(target) = components.get(&target) {
                let src = &node.id;
                let dst = &target.id;
                writeln!(out, "  cmp_{src} -. \"forbids\" .-> cmp_{dst}").unwrap();
                edge_count += 1;
            }
        }
    }

    let first_violation = edge_count;
    let violations: BTreeSet<_> = opts
        .violations
        .iter()
        .filter_map(|diag| {
            if diag.rule != Rule::ArchForbiddenDep {
                return None;
            }
            let entity = diag.entity.as_ref()?;
            let source = graph.owning_component(entity)?;
            components.get(&source)?;
            let target = violation_target(graph, diag, entity, &source)?;
            components.contains_key(&target).then_some((source, target))
        })
        .collect();
    for (source, target) in violations {
        let src = &components[&source].id;
        let dst = &components[&target].id;
        writeln!(out, "  cmp_{src} == \"VIOLATION\" ==> cmp_{dst}").unwrap();
        edge_count += 1;
    }

    for index in first_forbid..first_violation {
        writeln!(
            out,
            "  linkStyle {index} stroke:crimson,stroke-dasharray:5 4"
        )
        .unwrap();
    }
    for index in first_violation..edge_count {
        writeln!(out, "  linkStyle {index} stroke:crimson,stroke-width:4px").unwrap();
    }
    if components.values().any(|node| node.spec.external) {
        out.push_str(
            "  classDef external fill:#f3f4f6,stroke:#64748b,stroke-dasharray:5 4,color:#334155\n",
        );
    }
    out
}

struct Node<'a> {
    id: String,
    spec: &'a ComponentSpec,
}

type Components<'a> = BTreeMap<&'a EntityKey, Node<'a>>;

fn visible_components<'a>(graph: &'a Graph, focus: Option<&EntityKey>) -> Components<'a> {
    let component = |(key, entity): (&'a EntityKey, &'a Entity)| {
        let spec = entity.as_component()?;
        Some((
            key,
            Node {
                id: mermaid_id(key.id.as_str()),
                spec,
            },
        ))
    };
    let Some(focus) = focus else {
        return graph.entities.iter().filter_map(component).collect();
    };
    if graph
        .entities
        .get(focus)
        .and_then(|entity| entity.as_component())
        .is_none()
    {
        return BTreeMap::new();
    }
    let mut keys: BTreeSet<_> = graph.component_ancestors(focus).into_iter().collect();
    for edge in graph.outgoing(focus).iter().chain(graph.incoming(focus)) {
        if matches!(edge.rel, EdgeRel::Uses | EdgeRel::Forbids) {
            keys.extend([edge.src.clone(), edge.dst.clone()]);
        }
    }
    keys.iter()
        .filter_map(|key| graph.entities.get_key_value(key))
        .filter_map(component)
        .collect()
}

fn write_components(out: &mut String, components: &Components<'_>) {
    let mut children = BTreeMap::<Option<&EntityKey>, Vec<&EntityKey>>::new();
    for (&key, node) in components {
        let parent = node
            .spec
            .parent
            .as_ref()
            .and_then(|parent| components.get_key_value(&parent.key()))
            .map(|(&key, _)| key);
        children.entry(parent).or_default().push(key);
    }

    let mut unseen: BTreeSet<_> = components.keys().copied().collect();
    let roots = children.get(&None).into_iter().flatten().copied();
    let mut indent = String::from("  ");
    // Components in a malformed parent cycle have no root. Start the remaining
    // trees in key order and cut each cycle at the first already visited node.
    for root in roots.chain(components.keys().copied()) {
        if !unseen.contains(root) {
            continue;
        }
        let mut pending = vec![Some(root)];
        while let Some(step) = pending.pop() {
            let Some(key) = step else {
                indent.truncate(indent.len() - 2);
                writeln!(out, "{indent}end").unwrap();
                continue;
            };
            if !unseen.remove(key) {
                continue;
            }
            let Node { id, spec } = &components[key];
            let label = escape_label(key.id.as_str());
            let mut nested = children
                .get(&Some(key))
                .into_iter()
                .flatten()
                .rev()
                .copied()
                .filter(|child| unseen.contains(child))
                .peekable();
            if nested.peek().is_some() {
                pending.push(None);
                pending.extend(nested.map(Some));
                writeln!(out, "{indent}subgraph group_{id}[\"{label}\"]").unwrap();
                indent.push_str("  ");
            }
            let class = if spec.external { ":::external" } else { "" };
            writeln!(out, "{indent}cmp_{id}[\"{label}\"]{class}").unwrap();
        }
    }
}

fn mermaid_id(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(char::from(byte));
        } else {
            // Underscores only delimit escaped bytes, so distinct keys cannot collide.
            write!(out, "_{byte:02x}_").unwrap();
        }
    }
    out
}

fn escape_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        match ch {
            '"' | '#' | '%' | '&' | ':' | '<' | '>' | '\\' | '`' | '|' => {
                write!(out, "#{};", u32::from(ch)).unwrap();
            }
            ch if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') => out.push(' '),
            ch => out.push(ch),
        }
    }
    out
}

fn violation_target(
    graph: &Graph,
    diag: &AgentDiagnostic,
    entity: &EntityKey,
    source: &EntityKey,
) -> Option<EntityKey> {
    // AgentDiagnostic carries the reporting entity, while the two check producers
    // (model dependencies and live imports) place the target in the message.
    let message = diag.message.as_str();
    let modeled_target = message
        .strip_prefix(&format!("{entity} declares `uses` on forbidden component "))
        .or_else(|| {
            let details = message
                .strip_prefix(&format!("{entity} declares `uses` part "))
                .or_else(|| {
                    message.strip_prefix(&format!("{entity} (owned by {source}) directly `"))
                })?;
            let (_, target) = details.split_once(" in forbidden component ")?;
            Some(target)
        });
    let (field, delimiters): (_, &[_]) = if let Some(field) = modeled_target {
        (field, &[" (inherited from `", " [per: ", " — "])
    } else {
        let file = diag.loc.as_ref()?.file.to_str()?;
        let imported = message.strip_prefix(&format!("`{file}` ({source}) imports `"))?;
        let (_, target) = imported.split_once("` (")?;
        (
            target,
            &["), which is forbidden by `", ", re-exported at `"],
        )
    };
    // Consider every delimiter position because entity IDs can contain these tokens.
    // Ambiguous messages cannot reliably identify an edge.
    let mut targets = std::iter::once(field)
        .chain(delimiters.iter().copied().flat_map(|delimiter| {
            field
                .match_indices(delimiter)
                .map(|(index, _)| &field[..index])
        }))
        .filter_map(|candidate| candidate.parse::<EntityKey>().ok())
        .filter(|key| {
            graph
                .entities
                .get(key)
                .is_some_and(|entity| entity.as_component().is_some())
        });
    let target = targets.next()?;
    targets.next().is_none().then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_model::{Diagnostic, Entity, EntityKind, SourceLoc};
    use serde_json::{Value, json};

    const HOSTILE_ID: &str = "end \"[x](y)` | #34; <b>\n%%";
    const INTERFACE_ID: &str = "queue|\"v2\"";

    fn entity(fields: Value) -> Entity {
        let Value::Object(mut fields) = fields else {
            panic!("expected entity fields");
        };
        fields.insert("title".to_owned(), json!("Fixture"));
        Entity::from_raw_map(fields).unwrap()
    }

    fn component(id: &str) -> EntityKey {
        EntityKey::new(EntityKind::Component, id)
    }

    fn fixture() -> Vec<Entity> {
        let r = component;
        let via = EntityKey::new(EntityKind::Interface, INTERFACE_ID);
        [
            json!({"kind": "component", "id": "root", "forbids": [r("blocked")]}),
            json!({"kind": "component", "id": "middle", "parent": r("root")}),
            json!({
                "kind": "component", "id": "leaf", "parent": r("middle"),
                "uses": [
                    {"target": r("vendor"), "via": [via]},
                    r("blocked")
                ],
                "forbids": [r("outbound")]
            }),
            json!({"kind": "component", "id": "blocked"}),
            json!({"kind": "component", "id": "blocked-extra"}),
            json!({"kind": "component", "id": "client", "uses": [r("leaf")]}),
            json!({"kind": "component", "id": "outbound"}),
            json!({"kind": "component", "id": "inbound", "forbids": [r("leaf")]}),
            json!({
                "kind": "component", "id": "vendor", "external": true,
                "implements": [via],
                "uses": [r("a-b")]
            }),
            json!({"kind": "component", "id": "a-b"}),
            json!({"kind": "component", "id": "a_b"}),
            json!({"kind": "component", "id": HOSTILE_ID, "statement": HOSTILE_ID}),
            json!({"kind": "interface", "id": INTERFACE_ID, "mechanism": "api"}),
        ]
        .into_iter()
        .map(entity)
        .collect()
    }

    #[test]
    fn mermaid_renders_nested_stable_and_escaped_architecture() {
        let entities = fixture();
        let graph = Graph::build(entities.clone(), Vec::new());
        let reordered = Graph::build(entities.into_iter().rev().collect(), Vec::new());
        let opts = MermaidOptions::default();
        let diagram = render_architecture_mermaid(&graph, &opts);
        assert_eq!(diagram, render_architecture_mermaid(&reordered, &opts));
        assert_eq!(diagram, render_architecture_mermaid(&graph, &opts));
        assert!(diagram.starts_with("flowchart LR\n"));
        let groups = diagram
            .lines()
            .filter(|line| line.trim_start().starts_with("subgraph "));
        let ends = diagram.lines().filter(|line| line.trim() == "end");
        assert_eq!(groups.count(), 2);
        assert_eq!(ends.count(), 2);
        assert!(diagram.contains(concat!(
            "  subgraph group_root[\"root\"]\n",
            "    cmp_root[\"root\"]\n",
            "    subgraph group_middle[\"middle\"]\n",
            "      cmp_middle[\"middle\"]\n",
            "      cmp_leaf[\"leaf\"]\n",
            "    end\n",
            "  end\n"
        )));
        assert!(diagram.contains("[\"end #34;[x](y)#96; #124; #35;34; #60;b#62; #37;#37;\"]"));
        assert!(diagram.contains("cmp_a_2d_b[\"a-b\"]"));
        assert!(diagram.contains("cmp_a_5f_b[\"a_b\"]"));
        assert!(diagram.contains("cmp_vendor[\"vendor\"]:::external"));
        assert!(diagram.contains("classDef external"));
        assert!(diagram.contains("cmp_leaf -->|\"via queue#124;#34;v2#34;\"| cmp_vendor"));
        assert!(diagram.contains("cmp_client --> cmp_leaf"));
        let edges = diagram
            .lines()
            .filter(|line| line.contains(" -->") || line.contains(" -."));
        for (index, edge) in edges.enumerate() {
            if edge.contains(" -. \"forbids\" .-> ") {
                assert!(diagram.contains(&format!(
                    "linkStyle {index} stroke:crimson,stroke-dasharray:"
                )));
            }
        }
        assert!(diagram.contains("cmp_root -. \"forbids\" .-> cmp_blocked"));
    }

    #[test]
    fn mermaid_focus_keeps_only_direct_neighbors_and_ancestors() {
        let graph = Graph::build(fixture(), Vec::new());
        let mut opts = MermaidOptions {
            focus: Some(component("leaf")),
            ..MermaidOptions::default()
        };
        let diagram = render_architecture_mermaid(&graph, &opts);
        for id in [
            "root", "middle", "leaf", "blocked", "client", "inbound", "outbound", "vendor",
        ] {
            assert!(diagram.contains(&format!("[\"{id}\"]")), "{diagram}");
        }
        for id in ["a-b", "a_b", "blocked-extra"] {
            assert!(!diagram.contains(&format!("[\"{id}\"]")), "{diagram}");
        }
        assert!(diagram.contains("cmp_inbound -. \"forbids\" .-> cmp_leaf"));
        assert!(diagram.contains("cmp_leaf -. \"forbids\" .-> cmp_outbound"));

        opts.focus = Some(component("unknown"));
        assert_eq!(render_architecture_mermaid(&graph, &opts), "flowchart LR\n");
    }

    #[test]
    fn mermaid_overlays_model_and_live_import_violations() {
        let graph = Graph::build(fixture(), Vec::new());
        let live = Diagnostic::new(
            Rule::ArchForbiddenDep,
            "`src/client.rs` (component.client) imports `blocked::Thing` (component.blocked-extra, re-exported at `src/lib.rs:3` from `src/extra.rs`), which is forbidden by `component.client` (+2 more in file)",
        )
        .with_entity(component("client"))
        .with_loc(Some(SourceLoc { file: "src/client.rs".into(), line: 12 }));
        let violations = graph.enrich_diagnostics(&graph.diagnostics);
        let mut opts = MermaidOptions {
            violations: [violations, vec![graph.enrich_diagnostic(&live)]].concat(),
            ..MermaidOptions::default()
        };
        let diagram = render_architecture_mermaid(&graph, &opts);
        assert_eq!(
            diagram.matches(" == \"VIOLATION\" ==> ").count(),
            2,
            "{diagram}"
        );
        assert!(diagram.contains("cmp_leaf == \"VIOLATION\" ==> cmp_blocked\n"));
        assert!(diagram.contains("cmp_client == \"VIOLATION\" ==> cmp_blocked_2d_extra\n"));
        assert!(diagram.contains("stroke:crimson,stroke-width:4px"));

        opts.focus = Some(component("leaf"));
        let diagram = render_architecture_mermaid(&graph, &opts);
        assert_eq!(
            diagram.matches(" == \"VIOLATION\" ==> ").count(),
            1,
            "{diagram}"
        );
    }
}
