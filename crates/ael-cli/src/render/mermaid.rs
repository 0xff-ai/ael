//! Mermaid flowcharts of the component architecture.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ael_model::{
    AgentDiagnostic, ComponentForbid, ComponentRef, ComponentUse, DiagnosticDetail, EdgeRel,
    Entity, EntityBody, EntityKey, Graph, Rule,
};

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
        let targets: BTreeSet<_> = node.uses.iter().map(ael_model::ComponentUse::key).collect();
        for target in targets {
            if let Some(target) = components.get(&target) {
                let src = &node.id;
                let dst = &target.id;
                writeln!(out, "  {src} --> {dst}").unwrap();
                edge_count += 1;
            }
        }
    }

    let first_forbid = edge_count;
    for node in components.values() {
        let targets: BTreeSet<_> = node
            .forbids
            .iter()
            .map(ael_model::ComponentForbid::key)
            .collect();
        for target in targets {
            if let Some(target) = components.get(&target) {
                let src = &node.id;
                let dst = &target.id;
                writeln!(out, "  {src} -. \"forbids\" .-> {dst}").unwrap();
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
            let target = violation_target(diag)?;
            components
                .contains_key(target)
                .then_some((source, target.clone()))
        })
        .collect();
    for (source, target) in violations {
        let src = &components[&source].id;
        let dst = &components[&target].id;
        writeln!(out, "  {src} == \"VIOLATION\" ==> {dst}").unwrap();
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
    if components.values().any(|node| node.external) {
        out.push_str(
            "  classDef external fill:#f3f4f6,stroke:#64748b,stroke-dasharray:5 4,color:#334155\n",
        );
    }
    out
}

struct Node<'a> {
    id: String,
    raw_id: String,
    external: bool,
    parent: Option<&'a ComponentRef>,
    uses: &'a [ComponentUse],
    forbids: &'a [ComponentForbid],
}

type Components<'a> = BTreeMap<&'a EntityKey, Node<'a>>;

fn visible_components<'a>(graph: &'a Graph, focus: Option<&EntityKey>) -> Components<'a> {
    let component = |(key, entity): (&'a EntityKey, &'a Entity)| match &entity.body {
        EntityBody::Component(spec) => {
            let raw_id = mermaid_id(key.id.as_str());
            Some((
                key,
                Node {
                    id: format!("cmp_{raw_id}"),
                    raw_id,
                    external: false,
                    parent: spec.parent.as_ref(),
                    uses: &spec.uses,
                    forbids: &spec.forbids,
                },
            ))
        }
        EntityBody::Extern(_) => {
            let raw_id = mermaid_id(key.id.as_str());
            Some((
                key,
                Node {
                    id: format!("ext_{raw_id}"),
                    raw_id,
                    external: true,
                    parent: None,
                    uses: &[],
                    forbids: &[],
                },
            ))
        }
        _ => None,
    };
    let Some(focus) = focus else {
        return graph.entities.iter().filter_map(component).collect();
    };
    if graph
        .entities
        .get(focus)
        .filter(|entity| {
            matches!(
                entity.body,
                EntityBody::Component(_) | EntityBody::Extern(_)
            )
        })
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
            .parent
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
            let Node {
                id,
                raw_id,
                external,
                ..
            } = &components[key];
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
                writeln!(out, "{indent}subgraph group_{raw_id}[\"{label}\"]").unwrap();
                indent.push_str("  ");
            }
            let class = if *external { ":::external" } else { "" };
            writeln!(out, "{indent}{id}[\"{label}\"]{class}").unwrap();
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

fn violation_target(diag: &AgentDiagnostic) -> Option<&EntityKey> {
    match diag.detail.as_ref()? {
        DiagnosticDetail::ForbiddenComponent { target }
        | DiagnosticDetail::ForbiddenImport { target, .. } => Some(target),
        DiagnosticDetail::InvariantTriggers { .. } => None,
    }
}
