//! Mermaid flowcharts of the component architecture.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ael_model::{AgentDiagnostic, ComponentSpec, EdgeRel, Entity, EntityKey, Graph, Rule};
use itertools::Itertools as _;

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
                    .join(", ");
                writeln!(out, "  cmp_{src} -->|\"via {label}\"| cmp_{dst}").unwrap();
            }
            edge_count += 1;
        }
    }

    let first_forbid = edge_count;
    for node in components.values() {
        let targets: BTreeSet<_> = node
            .spec
            .forbids
            .iter()
            .map(ael_model::ComponentForbid::key)
            .collect();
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
        let file = diag.loc.as_ref()?.file.to_str()?.replace('\\', "/");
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
