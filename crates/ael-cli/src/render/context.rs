//! Self-contained Askama Markdown renderer on [`ContextEnvelope`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use ael_model::{ComponentForbid, ComponentUse, Entity, EntityKey, EntityKind};
use askama::Template;
use itertools::Itertools as _;
use serde_json::Value;

use crate::render::{
    DetailItem, code_fence_lang, code_list, format_component_forbid_inline,
    format_component_use_inline, format_direct_and_transitive, holds_in_detail, kind_label,
    owner_tag, tradeoff_details,
};
use ael_engine::{AnchorPinKind, ContextEnvelope, UnresolvedAnchor};
use ael_model::views::{
    CodeSnippet, OperationFootprint, ResolvedAnchor, SliceComponent, SliceConnection, SliceMember,
    SliceView, one_line,
};

fn shared_claims(env: &ContextEnvelope) -> BTreeSet<&EntityKey> {
    let mut links = BTreeMap::<_, BTreeSet<_>>::new();
    if env.roots.len() > 1 {
        for edge in &env.root_edges {
            for (root, claim) in [(&edge.src, &edge.dst), (&edge.dst, &edge.src)] {
                if env.roots.contains(root)
                    && !env.roots.contains(claim)
                    && matches!(
                        claim.kind,
                        EntityKind::Requirement | EntityKind::Invariant | EntityKind::Decision
                    )
                {
                    links.entry(claim).or_default().insert(root);
                }
            }
        }
    }
    links
        .into_iter()
        .filter_map(|(claim, roots)| (roots.len() > 1).then_some(claim))
        .collect()
}

/// Expand only the requested rows. Relations include references omitted from semantic traversal.
pub fn compact_context(env: &ContextEnvelope) -> String {
    if let ([root], [view]) = (env.roots.as_slice(), env.slices.as_slice()) {
        let mut direct = env.clone();
        direct.entities.retain(|entity| entity.key == *root);
        direct.resolved_anchors.clear();
        direct.unresolved_anchors.clear();
        direct.tradeoffs.clear();
        let mut markdown = render_context(&direct, None);
        markdown.push_str(&format!(
            "\nExpand the {} members with `ael inspect {root} --full`.\n",
            view.members.len()
        ));
        return markdown;
    }
    let mut groups = BTreeMap::<_, BTreeSet<_>>::new();
    let roots = &env.roots;
    for edge in &env.root_edges {
        if roots.contains(&edge.src) {
            groups
                .entry((&edge.src, Cow::Borrowed(edge.rel.as_str())))
                .or_default()
                .insert(&edge.dst);
        }
        if roots.contains(&edge.dst) {
            let inverse = edge
                .rel
                .inverse_label()
                .map(Cow::Borrowed)
                .unwrap_or_else(|| Cow::Owned(format!("incoming {}", edge.rel)));
            groups
                .entry((&edge.dst, inverse))
                .or_default()
                .insert(&edge.src);
        }
    }
    let mut lines = Vec::new();
    for ((root, relation), ids) in groups {
        let prefix = if roots.len() > 1 {
            format!("`{root}` ")
        } else {
            String::new()
        };
        lines.push(format!("{prefix}{relation}: {}", code_list(ids)));
    }
    let shared = shared_claims(env);
    let include = |key: &EntityKey| roots.contains(key) || shared.contains(key);
    let mut direct = env.clone();
    direct
        .entities
        .retain(|e| include(&e.key) || env.direct_invariants().contains(&e.key));
    direct.impl_bindings.retain(|key, _| include(key));
    direct.resolved_anchors.retain(|a| include(&a.entity));
    direct.unresolved_anchors.retain(|a| include(&a.entity));
    direct.tradeoffs.retain(|t| roots.contains(&t.key));
    render_context(
        &direct,
        Some(Neighborhood {
            relations: lines,
            decisions: env
                .entities
                .iter()
                .filter(|e| e.as_decision().is_some() && !include(&e.key))
                .collect(),
            omitted: env.full_neighbor_count - (direct.entities.len() - roots.len()),
            query: roots.iter().join(" "),
        }),
    )
}

struct Neighborhood<'a> {
    relations: Vec<String>,
    decisions: Vec<&'a Entity>,
    omitted: usize,
    query: String,
}

/// Render all selected context as Markdown.
pub fn context(env: &ContextEnvelope) -> String {
    render_context(env, None)
}

fn render_context(env: &ContextEnvelope, neighborhood: Option<Neighborhood<'_>>) -> String {
    let root_set: BTreeSet<&EntityKey> = env.roots.iter().collect();
    let is_single_root = env.roots.len() == 1;

    let title = match env.roots.as_slice() {
        [] => "no match".to_string(),
        roots if roots.len() <= 3 => roots.iter().join(", "),
        roots => format!("{} entities", roots.len()),
    };

    // 1. Must not violate: effective forbids (direct + ancestor-inherited),
    //    invariants (direct obligations first).
    let mut restrictions = Vec::new();
    for cmp in env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Component)
    {
        let is_root = root_set.contains(&cmp.key);
        if let Some(deps) = env.component_deps.get(&cmp.key)
            && !deps.forbids.is_empty()
        {
            let render_annotated = is_root && deps.forbids.iter().any(ComponentForbid::has_context);
            if render_annotated {
                for entry in &deps.forbids {
                    restrictions.push(format!(
                        "`{}` forbids {}",
                        cmp.key,
                        format_component_forbid_inline(entry)
                    ));
                }
            } else {
                restrictions.push(format!(
                    "`{}` forbids {}",
                    cmp.key,
                    code_list(deps.forbids.iter().map(|f| &f.target))
                ));
            }
        }
        if let Some(eff_list) = env.effective_forbids.get(&cmp.key) {
            for eff in eff_list {
                if let Some(ref parent) = eff.declared_by {
                    let reason_suffix = eff
                        .reason
                        .as_deref()
                        .map(|r| format!(": {r}"))
                        .unwrap_or_default();
                    restrictions.push(format!(
                        "`{}` forbids `{}` (inherited from `{}`){reason_suffix}",
                        cmp.key, eff.target, parent
                    ));
                }
            }
        }
    }

    // The compact view lists the owner among the direct relations of the root.
    let owner = |entity: &Entity| match neighborhood {
        Some(_) => String::new(),
        None => owner_tag(entity),
    };
    let row = |entity: &Entity, tag: &str, mut details: Vec<DetailItem>| {
        let is_root = root_set.contains(&entity.key);
        let normalized_title = ael_model::views::one_line(&entity.title);
        let statement = entity.headline().unwrap_or("");
        if is_root {
            if !is_single_root
                && !normalized_title.is_empty()
                && !statement.is_empty()
                && statement != normalized_title
            {
                details.insert(0, DetailItem::line(format!("title: {normalized_title}")));
            }
            if let Some(binding) = env.impl_bindings.get(&entity.key) {
                let packages: Vec<_> = binding
                    .package_refs()
                    .map(|package| package.name.as_str())
                    .collect();
                if !packages.is_empty() {
                    details.push(DetailItem::line(format!(
                        "packages: {}",
                        packages.join(", ")
                    )));
                }
                for anchor in &binding.code {
                    if let ael_model::CodeRef::File(file) = anchor {
                        let purpose = file
                            .purpose
                            .as_deref()
                            .map(|p| format!(" — {p}"))
                            .unwrap_or_default();
                        details.push(DetailItem::line(format!("file: `{file}`{purpose}")));
                    }
                }
                for gap in &binding.gaps {
                    let label = if binding.verifiers.is_empty() {
                        "unverified gap"
                    } else {
                        "partial gap"
                    };
                    details.push(DetailItem::line(format!("{label}: {}", gap.reason)));
                }
            }
            if !matches!(
                entity.key.kind,
                EntityKind::Invariant | EntityKind::Operation
            ) {
                details.extend(
                    entity
                        .description
                        .iter()
                        .map(|desc| DetailItem::line(format!("description: {desc}"))),
                );
            }
            if !matches!(
                entity.key.kind,
                EntityKind::Decision | EntityKind::Requirement | EntityKind::Tradeoff
            ) {
                details.extend(
                    entity
                        .rationale
                        .iter()
                        .map(|why| DetailItem::line(format!("rationale: {why}"))),
                );
            }
        }
        EntitySectionItem::new(
            is_root,
            entity.key.clone(),
            tag.to_string(),
            normalized_title,
            statement.to_string(),
            details,
        )
    };

    let mut inv_entities: Vec<&Entity> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Invariant)
        .collect();
    inv_entities.sort_by_key(|e| {
        let direct_rank = u8::from(!env.direct_invariants().contains(&e.key));
        let dist = env.entity_distance().get(&e.key).copied().unwrap_or(2);
        (direct_rank, dist, &e.key)
    });
    let mut invariants: Vec<EntitySectionItem> = inv_entities
        .into_iter()
        .map(|e| {
            let category = e
                .as_invariant()
                .map(|i| i.category.as_ref())
                .map(|c| format!(" [category: {c}]"))
                .unwrap_or_default();
            let mut details: Vec<_> = holds_in_detail(e.holds_in()).into_iter().collect();
            details.extend(
                e.description
                    .iter()
                    .map(|desc| DetailItem::line(format!("description: {desc}"))),
            );
            if let Some(inv) = e.as_invariant()
                && !inv.assumes.is_empty()
            {
                details.push(DetailItem::line(format!(
                    "assumes: {}",
                    code_list(&inv.assumes)
                )));
            }
            append_extra_fields(&e.extra, &[], &mut details);
            row(e, &category, details)
        })
        .collect();

    // 2. Verify after editing: deduplicated verifiers across visible entities.
    let verifiers = collect_verifiers(env, &root_set);

    let mut related_anchors: Vec<&ResolvedAnchor> = env
        .resolved_anchors
        .iter()
        .filter(|a| a.pinned != Some(AnchorPinKind::Verifier))
        .collect();
    related_anchors.sort_by_key(|a| {
        let root_rank = u8::from(!root_set.contains(&a.entity));
        let pin_rank = match a.pinned {
            Some(AnchorPinKind::Signature) => 0u8,
            None => 1,
            Some(AnchorPinKind::Verifier) => 2,
        };
        (root_rank, pin_rank, &a.file, a.start_line, &a.anchor)
    });
    let shown_has_pinned = related_anchors.iter().any(|a| a.pinned.is_some())
        || verifiers.iter().any(|c| c.has_pinned);
    let shown_has_dirty = related_anchors.iter().any(|a| a.dirty);
    let anchor_legend = (shown_has_pinned || shown_has_dirty).then(|| {
            let mut parts = Vec::new();
            if shown_has_pinned {
                parts.push(
                    "`[PINNED: signature|verifier]` = recorded in `.ael/ael.pins`; a change fails `ael check` until a spec owner runs `ael pin`",
                );
            }
            if shown_has_dirty {
                parts.push("`[DIRTY]` = modified vs `HEAD`");
            }
            parts.join("; ")
        });

    // Components.
    let components: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Component)
        .map(|cmp| {
            let mut details = Vec::new();
            if let Some(spec) = cmp.as_component()
                && spec.is_external()
            {
                details.push(DetailItem::line("external: true"));
            }
            if let Some(bind) = env.impl_bindings.get(&cmp.key) {
                let globs: Vec<_> = bind.glob_refs().collect();
                if !globs.is_empty() {
                    details.push(DetailItem::line(format!(
                        "code: {}",
                        globs
                            .iter()
                            .map(|glob| match glob.purpose.as_deref() {
                                Some(purpose) => format!("{} ({purpose})", glob.pattern),
                                None => glob.pattern.clone(),
                            })
                            .join(", ")
                    )));
                }
            }
            if let Some(sec) = env.security_bindings.get(&cmp.key)
                && let Some(privilege) = sec.privilege
            {
                details.push(DetailItem::line(format!("security.privilege: {privilege}")));
            }
            if let Some(deps) = env.component_deps.get(&cmp.key) {
                let is_root = root_set.contains(&cmp.key);
                if !deps.uses.is_empty() {
                    let render_annotated =
                        is_root && deps.uses.iter().any(ComponentUse::has_context);
                    if render_annotated {
                        for entry in &deps.uses {
                            details.push(DetailItem::line(format!(
                                "uses: {}",
                                format_component_use_inline(entry)
                            )));
                        }
                    } else {
                        details.push(DetailItem::line(format!(
                            "uses: {}",
                            code_list(deps.uses.iter().map(|u| &u.target))
                        )));
                    }
                }
            }
            append_extra_fields(&cmp.extra, &[], &mut details);
            row(cmp, "", details)
        })
        .collect();

    let append_security = |key: &EntityKey, details: &mut Vec<DetailItem>| {
        if let Some(sec) = env.security_bindings.get(key) {
            if let Some(integrity) = sec.integrity {
                details.push(DetailItem::line(format!("security.integrity: {integrity}")));
            }
            if let Some(confidentiality) = sec.confidentiality {
                details.push(DetailItem::line(format!(
                    "security.confidentiality: {confidentiality}"
                )));
            }
        }
    };

    // Interfaces.
    let interfaces: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Interface)
        .map(|iface| {
            let mech_tag = iface
                .as_interface()
                .map(|spec| format!(" [mechanism: {}]", spec.mechanism))
                .unwrap_or_default();
            let mut details = Vec::new();
            if let Some(protocol) = iface.extra.get("protocol") {
                let val = format_extra_value(protocol);
                if !val.is_empty() {
                    details.push(DetailItem::line(format!("protocol: {val}")));
                }
            }
            if let Some(spec) = iface.as_interface() {
                if let Some(compat) = spec.compatibility.as_deref()
                    && !compat.is_empty()
                {
                    details.push(DetailItem::line(format!("compatibility: {compat}")));
                }
                if !spec.preserves.is_empty() {
                    details.push(DetailItem::line(format!(
                        "preserves: {}",
                        code_list(&spec.preserves)
                    )));
                }
            }
            append_security(&iface.key, &mut details);
            let implementers = code_list(
                env.entities
                    .iter()
                    .filter(|e| {
                        e.as_component()
                            .is_some_and(|c| c.implements.iter().any(|r| r.key() == iface.key))
                    })
                    .map(|e| &e.key),
            );
            if !implementers.is_empty() {
                details.push(DetailItem::line(format!("implemented_by: {implementers}")));
            }
            if !root_set.contains(&iface.key)
                && let Some(bind) = env.impl_bindings.get(&iface.key)
                && !bind.code.is_empty()
            {
                details.push(DetailItem::line(format!(
                    "anchors: {}",
                    bind.code.iter().join(", ")
                )));
            }
            append_extra_fields(&iface.extra, &["protocol"], &mut details);
            row(iface, &mech_tag, details)
        })
        .collect();

    // States.
    let states: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::State)
        .map(|st| {
            let mut details = Vec::new();
            if let Some(spec) = st.as_state() {
                details.push(DetailItem::line(format!("access: {}", spec.access)));
                details.extend(
                    spec.guarantees
                        .answers()
                        .map(|(field, answer)| DetailItem::line(format!("{field}: {answer}"))),
                );
                if spec.phases.iter().any(|phase| phase.statement.is_some()) {
                    let phases = spec
                        .phases
                        .iter()
                        .map(|phase| match &phase.statement {
                            Some(statement) => format!("`{}` — {statement}", phase.name),
                            None => format!("`{}`", phase.name),
                        })
                        .collect();
                    details.push(DetailItem::unordered("phases:", phases));
                } else if !spec.phases.is_empty() {
                    details.push(DetailItem::line(format!(
                        "phases: [{}]",
                        spec.phases.iter().map(|phase| &phase.name).join(", ")
                    )));
                }
                if !spec.transitions.is_empty() {
                    let transitions = spec
                        .transitions
                        .iter()
                        .map(|t| {
                            let condition = t
                                .condition
                                .as_deref()
                                .map(|c| format!(" [when: {c}]"))
                                .unwrap_or_default();
                            format!(
                                "`{} -> {}` via [{}]{condition}",
                                t.from.name,
                                t.to.name,
                                code_list(&t.via)
                            )
                        })
                        .collect();
                    details.push(DetailItem::unordered("transitions:", transitions));
                }
            }
            append_security(&st.key, &mut details);
            append_extra_fields(&st.extra, &[], &mut details);
            row(st, &owner(st), details)
        })
        .collect();

    // Operations.
    let footprints_by_op: BTreeMap<&EntityKey, &OperationFootprint> = env
        .operation_footprints
        .iter()
        .map(|fp| (&fp.operation, fp))
        .collect();
    let operations: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Operation)
        .map(|op| {
            let mut details = Vec::new();
            if let Some(spec) = op.as_operation() {
                details.extend(
                    op.description
                        .iter()
                        .map(|desc| DetailItem::line(format!("description: {desc}"))),
                );
                if !spec.satisfies.is_empty() {
                    details.push(DetailItem::line(format!(
                        "satisfies: {}",
                        code_list(&spec.satisfies)
                    )));
                }
                if !spec.preserves.is_empty() {
                    details.push(DetailItem::line(format!(
                        "preserves: {}",
                        code_list(&spec.preserves)
                    )));
                }
                if !spec.pre.is_empty() {
                    details.push(DetailItem::line(format!("pre: {}", spec.pre.join("; "))));
                }
                if !spec.post.is_empty() {
                    details.push(DetailItem::line(format!("post: {}", spec.post.join("; "))));
                }
            }
            if let Some(fp) = footprints_by_op.get(&op.key) {
                if !fp.transitive_calls.is_empty() {
                    details.push(DetailItem::line(format!(
                        "calls: {}",
                        format_direct_and_transitive(&fp.calls, &fp.transitive_calls)
                    )));
                }
                if !fp.transitive_reads.is_empty() {
                    details.push(DetailItem::line(format!(
                        "reads: {}",
                        format_direct_and_transitive(&fp.direct_reads, &fp.transitive_reads)
                    )));
                }
                if !fp.transitive_writes.is_empty() {
                    details.push(DetailItem::line(format!(
                        "writes: {}",
                        format_direct_and_transitive(&fp.direct_writes, &fp.transitive_writes)
                    )));
                }
            }
            if let Some(sec) = env.security_bindings.get(&op.key)
                && !sec.sanitizes.is_empty()
            {
                details.push(DetailItem::line(format!(
                    "security.sanitizes: {}",
                    code_list(&sec.sanitizes)
                )));
            }
            if let Some(spec) = op.as_operation() {
                for (k, desc) in &spec.errors {
                    details.push(DetailItem::line(format!("error.{k}: {desc}")));
                }
            }
            append_extra_fields(&op.extra, &[], &mut details);
            row(op, &owner(op), details)
        })
        .collect();

    // Flows.
    let flows: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Flow)
        .filter_map(|flow| {
            let spec = flow.as_flow()?;
            let mut details = Vec::new();
            if let Some(ael_model::entity::FlowTrigger::Prose(trigger)) = &spec.trigger {
                details.push(DetailItem::line(format!("trigger: {trigger}")));
            }
            let steps: Vec<String> = spec
                .steps
                .iter()
                .filter_map(|step| match (&step.run, &step.action) {
                    (Some(target), Some(action)) => Some(format!("`{}` — {action}", target.key())),
                    (Some(target), None) => Some(format!("`{}`", target.key())),
                    (None, action) => action.clone(),
                })
                .collect();
            if !steps.is_empty() {
                details.push(DetailItem::ordered("steps:", steps));
            }
            append_extra_fields(&flow.extra, &[], &mut details);
            Some(row(flow, "", details))
        })
        .collect();

    // Requirements.
    let requirements: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Requirement)
        .map(|req| {
            let mut details = Vec::new();
            if let Some(priority) = req.extra.get("priority") {
                let val = format_extra_value(priority);
                if !val.is_empty() {
                    details.push(DetailItem::line(format!("priority: {val}")));
                }
            }
            if let Some(rationale) = req.rationale.as_deref()
                && !rationale.is_empty()
            {
                details.push(DetailItem::line(format!("rationale: {rationale}")));
            }
            append_extra_fields(&req.extra, &["priority"], &mut details);
            row(req, "", details)
        })
        .collect();

    // Slices. A single root lists its members in sections of its own.
    let slices: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter_map(|slice| {
            let members = &slice.as_slice()?.members;
            let mut details = Vec::new();
            if !(is_single_root && root_set.contains(&slice.key)) {
                details.push(DetailItem::line(format!("members: {}", code_list(members))));
            }
            append_extra_fields(&slice.extra, &[], &mut details);
            Some(row(slice, "", details))
        })
        .collect();

    // 4. Rationale: Decisions, Assumptions, Tradeoffs.
    let mut rationale_items: Vec<EntitySectionItem> = env
        .entities
        .iter()
        .filter(|e| matches!(e.key.kind, EntityKind::Decision | EntityKind::Assumption))
        .map(|item| {
            let mut details = Vec::new();
            if let Some(asm) = item.as_assumption()
                && !asm.if_broken.is_empty()
            {
                details.push(DetailItem::line(format!("if_broken: {}", asm.if_broken)));
            }
            if let Some(dec) = item.as_decision() {
                if let Some(rationale) = item.rationale.as_deref()
                    && !rationale.is_empty()
                {
                    details.push(DetailItem::line(format!("rationale: {rationale}")));
                }
                if !dec.rejected_alternatives.is_empty() {
                    let rejected: Vec<String> = dec
                        .rejected_alternatives
                        .iter()
                        .map(|(alt, why)| format!("`{alt}`: {why}"))
                        .collect();
                    details.push(DetailItem::line(format!(
                        "rejected_alternatives: {}",
                        rejected.join("; ")
                    )));
                }
            }
            append_extra_fields(&item.extra, &[], &mut details);
            row(item, "", details)
        })
        .collect();

    let entities_by_key: BTreeMap<&EntityKey, &Entity> =
        env.entities.iter().map(|e| (&e.key, e)).collect();
    let mut tradeoffs: Vec<EntitySectionItem> = env
        .tradeoffs
        .iter()
        .map(|trd| {
            let mut details = tradeoff_details(trd);
            if let Some(entity) = entities_by_key.get(&trd.key) {
                append_extra_fields(&entity.extra, &[], &mut details);
                row(entity, "", details)
            } else {
                EntitySectionItem::new(
                    root_set.contains(&trd.key),
                    trd.key.clone(),
                    String::new(),
                    String::new(),
                    trd.statement.clone(),
                    details,
                )
            }
        })
        .collect();

    let mut entity_sections = [
        ("Components", components),
        ("Interfaces", interfaces),
        ("States", states),
        ("Operations", operations),
        ("Flows", flows),
        ("Requirements", requirements),
        ("Slices", slices),
    ];
    let shared = shared_claims(env);
    let mut targets: Vec<EntitySectionItem> = entity_sections
        .iter_mut()
        .map(|(_, rows)| rows)
        .chain([&mut invariants, &mut rationale_items, &mut tradeoffs])
        .flat_map(|rows| rows.extract_if(.., |item| item.is_root || shared.contains(&item.key)))
        .collect();
    targets.sort_by_key(|row| row.is_root);
    for row in targets.iter_mut().filter(|row| !row.is_root) {
        row.headline = format!("Shared {} {}", kind_label(row.key.kind), row.headline);
    }
    let follow_up = targets
        .iter()
        .filter(|row| !row.is_root)
        .map(|row| &row.key)
        .join(" ");
    rationale_items.extend(tradeoffs);

    let single_root =
        (is_single_root && targets.len() == 1).then(|| targets.remove(0).into_single_root());
    let slice = single_root
        .as_ref()
        .and_then(|_| env.slices.first())
        .map(SliceSections::new);

    let compact = neighborhood.is_some();
    let tpl = InspectTemplate {
        neighborhood,
        compile_errors: &env.compile_errors,
        title,
        single_root,
        slice,
        empty_entities: env.entities.is_empty(),
        restrictions,
        invariants,
        verifiers,
        targets,
        related_anchors,
        unresolved_anchors: &env.unresolved_anchors,
        anchor_legend,
        snippets: &env.snippets,
        entity_sections,
        rationale_items,
    };
    let mut markdown = super::render_with_newline(tpl);
    if compact && !follow_up.is_empty() {
        markdown.push_str(&format!(
            "\nInspect shared claims with `ael inspect --full {follow_up}`.\n"
        ));
    }
    markdown
}

fn collect_verifiers(env: &ContextEnvelope, root_set: &BTreeSet<&EntityKey>) -> Vec<VerifierView> {
    // Key by (verifier target string, resolved file) so resolved anchors keep their file locations.
    struct Acc {
        loc: Option<String>,
        pinned: Option<AnchorPinKind>,
        dirty: bool,
        best_tier: u8,
        entities: BTreeSet<String>,
    }

    impl Acc {
        fn record(&mut self, entity: &EntityKey, tier: u8, purpose: Option<&str>) {
            self.best_tier = self.best_tier.min(tier);
            let mut claim = format!("`{entity}`");
            if let Some(purpose) = purpose {
                claim.push_str(&format!(" — {purpose}"));
            }
            self.entities.insert(claim);
        }
    }

    // Index all resolved verifier anchors by (entity, anchor).
    let mut resolved_lookup: BTreeMap<(&EntityKey, &str), Vec<&ResolvedAnchor>> = BTreeMap::new();
    for a in &env.resolved_anchors {
        resolved_lookup
            .entry((&a.entity, a.anchor.as_str()))
            .or_default()
            .push(a);
    }

    let mut by_key: BTreeMap<(String, String), Acc> = BTreeMap::new();

    for entity in &env.entities {
        let Some(bind) = env.impl_bindings.get(&entity.key) else {
            continue;
        };
        let entity_tier: u8 = if root_set.contains(&entity.key) {
            1
        } else if env.direct_invariants().contains(&entity.key) {
            2
        } else {
            3
        };

        for verifier in &bind.verifiers {
            let target_key = verifier.to_string();
            let lookup_name = verifier.display_target();

            if let Some(matches) = resolved_lookup.get(&(&entity.key, lookup_name.as_str())) {
                for ra in matches {
                    let dedup_key = (target_key.clone(), ra.file.clone());
                    let entry = by_key.entry(dedup_key).or_insert_with(|| Acc {
                        loc: Some(format!("{}:{}-{}", ra.file, ra.start_line, ra.end_line)),
                        pinned: ra.pinned,
                        dirty: ra.dirty,
                        best_tier: entity_tier,
                        entities: BTreeSet::new(),
                    });
                    entry.record(&entity.key, entity_tier, verifier.purpose());
                    if ra.pinned.is_some() {
                        entry.pinned = ra.pinned;
                    }
                    entry.dirty |= ra.dirty;
                }
            } else {
                let file_str = if verifier.kind() == ael_model::VerifierKind::File {
                    verifier.display_target()
                } else {
                    String::new()
                };
                let dedup_key = (target_key, file_str.clone());
                let entry = by_key.entry(dedup_key).or_insert_with(|| Acc {
                    loc: (!file_str.is_empty()).then_some(file_str),
                    pinned: None,
                    dirty: false,
                    best_tier: entity_tier,
                    entities: BTreeSet::new(),
                });
                entry.record(&entity.key, entity_tier, verifier.purpose());
            }
        }
    }

    let mut ranked: Vec<(u8, String, Option<String>, VerifierView)> = by_key
        .into_iter()
        .map(|((target, _), acc)| {
            let mut badges = String::new();
            if let Some(kind) = acc.pinned {
                badges.push_str(&format!(" [PINNED: {kind}]"));
            }
            if acc.dirty {
                badges.push_str(" [DIRTY]");
            }
            let view = VerifierView {
                target: target.clone(),
                loc: acc.loc.clone(),
                badges,
                has_pinned: acc.pinned.is_some(),
                entities: acc.entities.into_iter().join(", "),
            };
            (acc.best_tier, target, acc.loc, view)
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
    ranked.into_iter().map(|(_, _, _, view)| view).collect()
}

fn append_extra_fields(
    extra: &BTreeMap<String, Value>,
    skip_keys: &[&str],
    out: &mut Vec<DetailItem>,
) {
    for (k, v) in extra {
        if skip_keys.contains(&k.as_str()) {
            continue;
        }
        let formatted = format_extra_value(v);
        if !formatted.is_empty() {
            out.push(DetailItem::line(format!("{k}: {formatted}")));
        }
    }
}

fn format_extra_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(format_extra_value)
            .filter(|s| !s.is_empty())
            .join(", "),
        Value::Object(map) => {
            if let (Some(Value::String(kind)), Some(Value::String(id))) =
                (map.get("kind"), map.get("id"))
                && map.len() == 2
            {
                return format!("`{kind}.{id}`");
            }
            serde_json::to_string(v).unwrap_or_default()
        }
    }
}

#[derive(Template)]
#[template(path = "inspect.md", escape = "none")]
struct InspectTemplate<'a> {
    neighborhood: Option<Neighborhood<'a>>,
    compile_errors: &'a [String],
    title: String,
    single_root: Option<SingleRootView>,
    slice: Option<SliceSections<'a>>,
    empty_entities: bool,
    restrictions: Vec<String>,
    invariants: Vec<EntitySectionItem>,
    verifiers: Vec<VerifierView>,
    targets: Vec<EntitySectionItem>,
    related_anchors: Vec<&'a ResolvedAnchor>,
    unresolved_anchors: &'a [UnresolvedAnchor],
    anchor_legend: Option<String>,
    snippets: &'a [CodeSnippet],
    entity_sections: [(&'static str, Vec<EntitySectionItem>); 7],
    rationale_items: Vec<EntitySectionItem>,
}

/// Members of a slice by kind, the components they cross, and what the slice leaves out.
struct SliceSections<'a> {
    members: Vec<(&'static str, Vec<&'a SliceMember>)>,
    components: &'a [SliceComponent],
    connected: Vec<(&'a SliceConnection, String)>,
}

impl<'a> SliceSections<'a> {
    fn new(view: &'a SliceView) -> Self {
        Self {
            members: view
                .members
                .chunk_by(|a, b| a.entity.kind == b.entity.kind)
                .map(|group| (kind_label(group[0].entity.kind), group.iter().collect()))
                .collect(),
            components: &view.components,
            connected: view
                .connected
                .iter()
                .map(|connection| (connection, describe_edges(connection)))
                .collect(),
        }
    }
}

/// The references of a connected entity, read from its side: ``writes `state.log`; step of `flow.x` ``.
fn describe_edges(connection: &SliceConnection) -> String {
    let mut by_relation: BTreeMap<String, BTreeSet<&EntityKey>> = BTreeMap::new();
    for edge in &connection.edges {
        let (relation, member) = if edge.src == connection.entity {
            (edge.rel.as_str(), &edge.dst)
        } else {
            // Only the fields of a repo-local schema have no inverse, and they connect nothing.
            let inverse = edge.rel.inverse_label();
            (inverse.unwrap_or(edge.rel.as_str()), &edge.src)
        };
        by_relation
            .entry(relation.replace('_', " "))
            .or_default()
            .insert(member);
    }
    by_relation
        .into_iter()
        .map(|(relation, members)| format!("{relation} {}", code_list(members)))
        .join("; ")
}

struct SingleRootView {
    heading: String,
    statement: Option<String>,
    details: Vec<DetailItem>,
}

struct VerifierView {
    target: String,
    loc: Option<String>,
    badges: String,
    has_pinned: bool,
    entities: String,
}

struct EntitySectionItem {
    is_root: bool,
    key: EntityKey,
    tag: String,
    title: String,
    statement: String,
    headline: String,
    details: Vec<DetailItem>,
}

impl EntitySectionItem {
    fn new(
        is_root: bool,
        key: EntityKey,
        tag: String,
        title: String,
        statement: String,
        details: Vec<DetailItem>,
    ) -> Self {
        let summary = if statement.is_empty() {
            title.as_str()
        } else {
            statement.as_str()
        };
        let headline = if is_root {
            format!("{} `{key}`{tag} — {summary}", kind_label(key.kind))
        } else {
            format!("`{key}`{tag} — {summary}")
        };
        Self {
            is_root,
            key,
            tag,
            title,
            statement,
            headline,
            details,
        }
    }

    fn into_single_root(self) -> SingleRootView {
        let statement = (!self.statement.is_empty()).then_some(self.statement);
        let (heading, statement) = if self.title.is_empty() {
            (
                format!("{} `{}`{}", kind_label(self.key.kind), self.key, self.tag),
                statement,
            )
        } else {
            let statement = statement.filter(|s| s != &self.title);
            (
                format!(
                    "{} `{}`{} — {}",
                    kind_label(self.key.kind),
                    self.key,
                    self.tag,
                    self.title
                ),
                statement,
            )
        };
        SingleRootView {
            heading,
            statement,
            details: self.details,
        }
    }
}
