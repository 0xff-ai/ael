//! Self-contained Askama Markdown renderer on [`ContextEnvelope`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Write as _};

use ael_model::{
    ComponentForbid, ComponentUse, ConfigGateSpec, Entity, EntityBody, EntityKey, EntityKind,
    SourceAnchor, Step, StepTarget, entity::FlowTrigger,
};
use askama::Template;
use itertools::Itertools as _;
use serde_json::Value;

use crate::context::{
    AnchorLockKind, CodeSnippet, ContextEnvelope, OperationFootprint, ResolvedAnchor,
    UnresolvedAnchor,
};
use crate::render::{
    code_fence_lang, code_list, format_bound_inline, format_component_forbid_inline,
    format_component_use_inline, format_config_gate, format_config_gates,
    format_direct_and_transitive, format_measure_bound_inline, render_tradeoff_item,
};

/// Maximum number of out-of-file anchors shown under a finite token budget (`--max-tokens 0`
/// disables this cap).
pub(crate) const MAX_RELATED_ANCHORS_FINITE: usize = 5;
/// Maximum number of deduplicated verifiers shown under a finite token budget
/// (`--max-tokens 0` disables this cap).
pub(crate) const MAX_VERIFIERS_FINITE: usize = 10;

impl ContextEnvelope {
    /// Render this envelope as compact Markdown, clamped to `self.budget`.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let raw = self.render_markdown_unclamped();
        let (clamped, _) = self.budget.clamp(&raw);
        clamped
    }

    pub(crate) fn render_markdown_unclamped(&self) -> String {
        let empty = BTreeSet::new();
        self.render_markdown_view(&self.snippets, &empty)
    }

    /// Omitted binding details in the final, budgeted view.
    pub(crate) fn capped_section_counts(&self) -> (usize, usize, usize) {
        if self.budget.limit().is_none() {
            return (0, 0, 0);
        }
        let anchors = collect_bindings(self, &BTreeSet::new());
        (
            anchors.related_anchors_omitted,
            anchors.verifiers_omitted,
            anchors.purposes_omitted,
        )
    }

    pub(super) fn visible_verifier_purposes(&self) -> usize {
        collect_bindings(self, &BTreeSet::new())
            .verifiers
            .iter()
            .flat_map(|v| &v.claims)
            .filter(|(_, purpose)| purpose.is_some())
            .count()
    }

    /// Render over a filtered view of `self` during the token budget search.
    pub(crate) fn render_markdown_view(
        &self,
        snippets: &[CodeSnippet],
        excluded_entities: &BTreeSet<&EntityKey>,
    ) -> String {
        let is_included = |key: &EntityKey| !excluded_entities.contains(key);
        let root_set: BTreeSet<&EntityKey> = self.roots.iter().collect();

        let title = if self.roots.is_empty() {
            "no match".to_string()
        } else {
            self.roots.iter().join(", ")
        };

        let visible_entities: Vec<&Entity> = self
            .entities
            .iter()
            .filter(|e| is_included(&e.key))
            .collect();

        let unresolved_visible: Vec<&UnresolvedAnchor> = self
            .unresolved_anchors
            .iter()
            .filter(|a| is_included(&a.entity))
            .collect();

        let gates_by_entity: BTreeMap<&EntityKey, &[ConfigGateSpec]> = self
            .config_gates
            .iter()
            .filter(|entry| is_included(&entry.entity))
            .map(|entry| (&entry.entity, entry.gates.as_slice()))
            .collect();
        let expanded =
            |entity: &Entity| self.budget.limit().is_none() || root_set.contains(&entity.key);
        let qualifications = |entity: &Entity| {
            let mut details = Vec::new();
            if let Some(gates) = gates_by_entity.get(&entity.key) {
                details.push(format!("`when`: {}", format_config_gates(gates)));
            }
            // A condition in the description can change the meaning of the whole claim.
            let claim = matches!(
                entity.key.kind,
                EntityKind::Requirement
                    | EntityKind::Constraint
                    | EntityKind::Invariant
                    | EntityKind::Operation
                    | EntityKind::Flow
            );
            let full = claim || expanded(entity);
            if let Some(description) = &entity.description
                && full
            {
                details.push(description.clone());
            }
            if let Some(rationale) = &entity.rationale
                && (full || entity.key.kind == EntityKind::Decision)
            {
                details.push(format!("`rationale`: {rationale}"));
            }
            details
        };

        // 1. Must not violate: effective forbids (direct + ancestor-inherited), effects.forbids,
        //    invariants & constraints (direct obligations first).
        let mut must_not_violate_boundaries = Vec::new();
        for cmp in visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Component)
        {
            let is_root = root_set.contains(&cmp.key);
            if let Some(deps) = self.component_deps.get(&cmp.key)
                && !deps.forbids.is_empty()
            {
                let render_annotated =
                    is_root && deps.forbids.iter().any(ComponentForbid::has_context);
                if render_annotated {
                    for entry in &deps.forbids {
                        must_not_violate_boundaries.push(format!(
                            "`{}` forbids {}",
                            cmp.key,
                            format_component_forbid_inline(entry)
                        ));
                    }
                } else {
                    must_not_violate_boundaries.push(format!(
                        "`{}` forbids {}",
                        cmp.key,
                        code_list(deps.forbids.iter().map(|f| &f.target))
                    ));
                }
            }
            if let Some(eff_list) = self.effective_forbids.get(&cmp.key) {
                for eff in eff_list {
                    if let Some(ref parent) = eff.declared_by {
                        let reason_suffix = eff
                            .reason
                            .as_deref()
                            .map(|r| format!(": {r}"))
                            .unwrap_or_default();
                        must_not_violate_boundaries.push(format!(
                            "`{}` forbids `{}` (inherited from `{}`){reason_suffix}",
                            cmp.key, eff.target, parent
                        ));
                    }
                }
            }
        }

        let mut must_not_violate_effects = Vec::new();
        let mut emitted_effect_entities: BTreeSet<&EntityKey> = BTreeSet::new();
        for e in &visible_entities {
            let effects = match &e.body {
                EntityBody::Operation(op) => &op.effects,
                EntityBody::Flow(flow) => &flow.effects,
                _ => continue,
            };
            if !effects.forbids.is_empty() {
                must_not_violate_effects.push(format!(
                    "`{}` forbids effects: [{}]",
                    e.key,
                    effects.forbids.iter().join(", ")
                ));
                emitted_effect_entities.insert(&e.key);
            }
        }
        for (flow_key, forbids) in &self.enforced_flow_forbids {
            if emitted_effect_entities.contains(flow_key) || forbids.is_empty() {
                continue;
            }
            must_not_violate_effects.push(format!(
                "`{flow_key}` forbids effects: [{}]",
                forbids.iter().join(", ")
            ));
        }

        let mut inv_entities: Vec<&Entity> = visible_entities
            .iter()
            .copied()
            .filter(|e| matches!(e.key.kind, EntityKind::Invariant | EntityKind::Constraint))
            .collect();
        inv_entities.sort_by_key(|e| {
            let direct_rank = u8::from(!self.direct_invariants.contains(&e.key));
            let dist = self.entity_distance.get(&e.key).copied().unwrap_or(2);
            (direct_rank, dist, &e.key)
        });
        let invariants: Vec<InvariantRowView<'_>> = inv_entities
            .into_iter()
            .map(|e| {
                let category = e
                    .as_invariant()
                    .map(|i| i.category.as_ref())
                    .or_else(|| e.as_constraint().map(|c| c.category.as_ref()))
                    .map(|c| format!(" [{c}]"))
                    .unwrap_or_default();
                let mut details = qualifications(e);
                if let Some(inv) = e.as_invariant() {
                    append_refs(&mut details, "assumes", &inv.assumes);
                }
                if let Some(bounds) = self.entity_bounds.get(&e.key)
                    && !bounds.is_empty()
                {
                    details.push(format!(
                        "`bounds`: {}",
                        bounds
                            .iter()
                            .map(|b| format_bound_inline(b, false))
                            .join(", ")
                    ));
                }
                append_extra_fields(&e.extra, &[], &mut details);
                InvariantRowView {
                    key: &e.key,
                    category,
                    statement: e.headline().unwrap_or(""),
                    details,
                }
            })
            .collect();

        let anchors = collect_bindings(self, excluded_entities);
        let mut badges = anchors
            .related_anchors
            .iter()
            .map(|a| &a.badges)
            .chain(anchors.verifiers.iter().map(|v| &v.badges));
        let mut legend = Vec::new();
        if badges.clone().any(|b| b.locked.is_some()) {
            legend.push("Review changes to entries marked `LOCKED` before updating `.ael/ael.lock` with `ael lock`.");
        }
        if badges.any(|b| b.dirty) {
            legend.push("`[DIRTY]` marks lines changed since `HEAD`.");
        }
        let anchor_legend = (!legend.is_empty()).then(|| legend.join(" "));

        let snippet_views: Vec<SnippetView<'_>> = snippets
            .iter()
            .map(|s| SnippetView {
                anchor: &s.anchor,
                file: &s.file,
                start_line: s.start_line,
                end_line: s.end_line,
                truncated: s.truncated,
                lang: code_fence_lang(&s.file),
                body: s.body.trim_end_matches('\n'),
            })
            .collect();

        // Components.
        let components: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Component)
            .map(|cmp| {
                let mut details = qualifications(cmp);
                if let Some(bind) = self.impl_bindings.get(&cmp.key)
                    && !bind.owns.is_empty()
                {
                    details.push(format!("`owns`: {}", bind.owns.join(", ")));
                }
                if let Some(sec) = self.security_bindings.get(&cmp.key)
                    && let Some(privilege) = sec.privilege
                {
                    details.push(format!("`security.privilege`: {privilege}"));
                }
                if let Some(deps) = self.component_deps.get(&cmp.key) {
                    let is_root = root_set.contains(&cmp.key);
                    if !deps.uses.is_empty() {
                        let render_annotated =
                            is_root && deps.uses.iter().any(ComponentUse::has_context);
                        if render_annotated {
                            for entry in &deps.uses {
                                details.push(format!(
                                    "`uses`: {}",
                                    format_component_use_inline(entry)
                                ));
                            }
                        } else {
                            details.push(format!(
                                "`uses`: {}",
                                deps.uses.iter().map(|u| &u.target).join(", ")
                            ));
                        }
                    }
                    if !deps.forbids.is_empty() && !is_root {
                        details.push(format!(
                            "`forbids`: {}",
                            deps.forbids.iter().map(|f| &f.target).join(", ")
                        ));
                    }
                }
                append_extra_fields(&cmp.extra, &[], &mut details);
                EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&cmp.key),
                    headline: format!("`{}` — {}", cmp.key, cmp.headline().unwrap_or("")),
                    details,
                }
            })
            .collect();

        // Interfaces.
        let interfaces: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Interface)
            .map(|iface| {
                let mech_tag = iface
                    .as_interface()
                    .map(|spec| format!(" [{}]", spec.mechanism))
                    .unwrap_or_default();
                let mut details = qualifications(iface);
                if let Some(protocol) = iface.extra.get("protocol") {
                    let val = format_extra_value(protocol);
                    if !val.is_empty() {
                        details.push(format!("`protocol`: {val}"));
                    }
                }
                if let Some(spec) = iface.as_interface() {
                    if let Some(compat) = spec.compatibility.as_deref()
                        && !compat.is_empty()
                    {
                        details.push(format!("`compatibility`: {compat}"));
                    }
                    if let Some(delivery) = spec.delivery.as_deref()
                        && !delivery.is_empty()
                    {
                        details.push(format!("`delivery`: {delivery}"));
                    }
                    append_refs(&mut details, "preserves", &spec.preserves);
                }
                if let Some(sec) = self.security_bindings.get(&iface.key) {
                    if let Some(integrity) = sec.integrity {
                        details.push(format!("`security.integrity`: {integrity}"));
                    }
                    if let Some(confidentiality) = sec.confidentiality {
                        details.push(format!("`security.confidentiality`: {confidentiality}"));
                    }
                }
                let implementers = code_list(
                    visible_entities
                        .iter()
                        .filter(|e| {
                            e.as_component()
                                .is_some_and(|c| c.implements.iter().any(|r| r.key() == iface.key))
                        })
                        .map(|e| &e.key),
                );
                if !implementers.is_empty() {
                    details.push(format!("`implemented_by`: {implementers}"));
                }
                if let Some(bind) = self.impl_bindings.get(&iface.key)
                    && !bind.code.is_empty()
                {
                    details.push(format!("`anchors`: {}", bind.code.iter().join(", ")));
                }
                append_extra_fields(&iface.extra, &["protocol"], &mut details);
                EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&iface.key),
                    headline: format!(
                        "`{}`{mech_tag} — {}",
                        iface.key,
                        iface.headline().unwrap_or("")
                    ),
                    details,
                }
            })
            .collect();

        // States.
        let states: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::State)
            .map(|st| {
                let mut details = qualifications(st);
                if let Some(spec) = st.as_state() {
                    if expanded(st) {
                        if let Some(source) = &spec.derived_from {
                            details.push(format!("`derived_from`: `{source}`"));
                        }
                        if let Some(policy) = &spec.invalidation {
                            details.push(format!("`invalidation`: {policy}"));
                        }
                        if let Some(consistency) = &spec.consistency {
                            details.push(format!("`consistency`: {consistency}"));
                        }
                        append_refs(&mut details, "preserves", &spec.preserves);
                    }
                    if !spec.phases.is_empty() {
                        details.push(format!("`phases`: [{}]", spec.phases.join(", ")));
                    }
                    for t in &spec.transitions {
                        let condition = t
                            .condition
                            .as_deref()
                            .map(|c| format!(" [when: {c}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "`{} -> {}` via [{}]{condition}",
                            t.from,
                            t.to,
                            t.via.iter().join(", ")
                        ));
                    }
                }
                if let Some(sec) = self.security_bindings.get(&st.key) {
                    if let Some(integrity) = sec.integrity {
                        details.push(format!("`security.integrity`: {integrity}"));
                    }
                    if let Some(confidentiality) = sec.confidentiality {
                        details.push(format!("`security.confidentiality`: {confidentiality}"));
                    }
                }
                append_extra_fields(&st.extra, &[], &mut details);
                EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&st.key),
                    headline: format!("`{}` — {}", st.key, st.headline().unwrap_or("")),
                    details,
                }
            })
            .collect();

        // Operations.
        let footprints_by_op: BTreeMap<&EntityKey, &OperationFootprint> = self
            .operation_footprints
            .iter()
            .map(|fp| (&fp.operation, fp))
            .collect();
        let operations: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter_map(|op| {
                let spec = op.as_operation()?;
                let mut details = qualifications(op);
                append_refs(&mut details, "preserves", &spec.preserves);
                append_refs(&mut details, "satisfies", &spec.satisfies);
                if !spec.pre.is_empty() {
                    details.push(format!("`pre`: {}", spec.pre.join("; ")));
                }
                if !spec.post.is_empty() {
                    details.push(format!("`post`: {}", spec.post.join("; ")));
                }
                if let Some(fp) = footprints_by_op.get(&op.key) {
                    if !fp.transitive_calls.is_empty() {
                        details.push(format!(
                            "`calls`: {}",
                            format_direct_and_transitive(&fp.calls, &fp.transitive_calls, true)
                        ));
                    }
                    if !fp.transitive_reads.is_empty() {
                        details.push(format!(
                            "`reads`: {}",
                            format_direct_and_transitive(
                                &fp.direct_reads,
                                &fp.transitive_reads,
                                true
                            )
                        ));
                    }
                    if !fp.transitive_writes.is_empty() {
                        details.push(format!(
                            "`writes`: {}",
                            format_direct_and_transitive(
                                &fp.direct_writes,
                                &fp.transitive_writes,
                                true
                            )
                        ));
                    }
                    if !fp.transitive_effects.is_empty() {
                        details.push(format!(
                            "`effects`: {}",
                            format_direct_and_transitive(
                                &fp.direct_effects,
                                &fp.transitive_effects,
                                false
                            )
                        ));
                    }
                }
                if let Some(sec) = self.security_bindings.get(&op.key)
                    && !sec.sanitizes.is_empty()
                {
                    details.push(format!(
                        "`security.sanitizes`: {}",
                        code_list(&sec.sanitizes)
                    ));
                }
                for (k, desc) in &spec.errors {
                    details.push(format!("`error.{k}`: {desc}"));
                }
                append_extra_fields(&op.extra, &[], &mut details);
                Some(EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&op.key),
                    headline: format!("`{}` — {}", op.key, op.headline().unwrap_or("")),
                    details,
                })
            })
            .collect();

        // Flows.
        let flows: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter_map(|flow| {
                let spec = flow.as_flow()?;
                let mut details = qualifications(flow);
                if let Some(trigger) = &spec.trigger {
                    details.push(match trigger {
                        FlowTrigger::Operation(op) => format!("`trigger`: `{op}`"),
                        FlowTrigger::Prose(text) => format!("`trigger`: {text}"),
                    });
                }
                append_refs(&mut details, "watches", &spec.watches);
                append_refs(&mut details, "recovers", &spec.recovers);
                append_refs(&mut details, "preserves", &spec.preserves);
                append_refs(&mut details, "satisfies", &spec.satisfies);
                details.extend(spec.steps.iter().map(format_step));
                append_extra_fields(&flow.extra, &[], &mut details);
                Some(EntitySectionItem {
                    flow: true,
                    root: root_set.contains(&flow.key),
                    headline: format!("`{}` [{}] — {}", flow.key, spec.mode, flow.statement),
                    details,
                })
            })
            .collect();

        // Requirements.
        let requirements: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Requirement)
            .map(|req| {
                let mut details = qualifications(req);
                if let Some(priority) = req.extra.get("priority") {
                    let val = format_extra_value(priority);
                    if !val.is_empty() {
                        details.push(format!("`priority`: {val}"));
                    }
                }
                if let Some(bounds) = self.entity_bounds.get(&req.key)
                    && !bounds.is_empty()
                {
                    details.push(format!(
                        "`bounds`: {}",
                        bounds
                            .iter()
                            .map(|b| format_bound_inline(b, false))
                            .join(", ")
                    ));
                }
                append_extra_fields(&req.extra, &["priority"], &mut details);
                EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&req.key),
                    headline: format!("`{}` — {}", req.key, req.headline().unwrap_or("")),
                    details,
                }
            })
            .collect();

        // Measures.
        let measures: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Measure)
            .filter_map(|msr| {
                let spec = msr.as_measure()?;
                let unit_tag = if spec.unit.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", spec.unit)
                };
                let mut details = qualifications(msr);
                if let Some(bounds) = self.measure_bounds.get(&msr.key)
                    && !bounds.is_empty()
                {
                    details.push(format!(
                        "`bounds`: {}",
                        bounds.iter().map(format_measure_bound_inline).join(", ")
                    ));
                }
                append_extra_fields(&msr.extra, &[], &mut details);
                Some(EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&msr.key),
                    headline: format!("`{}`{unit_tag} — {}", msr.key, msr.headline().unwrap_or("")),
                    details,
                })
            })
            .collect();

        // 4. Rationale: Decisions, Assumptions, Configs and Tradeoffs.
        let reasoning_entities: Vec<&Entity> = visible_entities
            .iter()
            .copied()
            .filter(|e| {
                matches!(
                    e.key.kind,
                    EntityKind::Decision | EntityKind::Assumption | EntityKind::Config
                )
            })
            .collect();
        let mut rationale_items: Vec<EntitySectionItem> = reasoning_entities
            .iter()
            .copied()
            .map(|item| {
                let mut details = qualifications(item);
                if let Some(asm) = item.as_assumption() {
                    if expanded(item) || asm.status == ael_model::AssumptionStatus::Challenged {
                        details.push(format!("`status`: {}", asm.status));
                    }
                    if !asm.if_broken.is_empty() {
                        details.push(format!("`if_broken`: {}", asm.if_broken));
                    }
                }
                if let Some(dec) = item.as_decision()
                    && !dec.rejected_alternatives.is_empty()
                {
                    let rejected: Vec<String> = dec
                        .rejected_alternatives
                        .iter()
                        .map(|(alt, why)| format!("`{alt}`: {why}"))
                        .collect();
                    details.push(format!("`rejected_alternatives`: {}", rejected.join("; ")));
                }
                if let Some(cfg) = item.as_config() {
                    let mut cfg_parts = vec![format!("set_at: {}", cfg.set_at)];
                    if let Some(default_val) = cfg.default.as_deref() {
                        cfg_parts.push(format!("default: {default_val}"));
                    }
                    if !cfg.values.is_empty() {
                        cfg_parts.push(format!("values: [{}]", cfg.values.join(", ")));
                    }
                    details.push(cfg_parts.join(" | "));
                    if !expanded(item)
                        && let Some(desc) = item.description.as_deref()
                        && let Some(first_line) =
                            desc.lines().map(str::trim).find(|l| !l.is_empty())
                    {
                        details.push(format!("`description`: {first_line}"));
                    }
                }
                append_extra_fields(&item.extra, &[], &mut details);
                EntitySectionItem {
                    flow: false,
                    root: root_set.contains(&item.key),
                    headline: format!("`{}` — {}", item.key, item.headline().unwrap_or("")),
                    details,
                }
            })
            .collect();

        let tradeoff_blocks: Vec<String> = self
            .tradeoffs
            .iter()
            .filter(|trd| is_included(&trd.key))
            .map(|trd| {
                let mut buf = String::new();
                render_tradeoff_item(&mut buf, trd, false);
                buf.trim_end_matches('\n').to_string()
            })
            .collect();

        // A footprint can reach beyond the visible operations. These conditions may
        // apply to mutually exclusive branches, so never join them as a caller's `when`.
        let shown: BTreeSet<_> = gates_by_entity
            .iter()
            .filter(|(key, _)| key.kind == EntityKind::Operation)
            .flat_map(|(_, gates)| gates.iter())
            .collect();
        let callee_gates = visible_entities
            .iter()
            .filter_map(|entity| footprints_by_op.get(&entity.key))
            .flat_map(|fp| &fp.config_gates)
            .filter(|gate| !shown.contains(gate))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(format_config_gate)
            .collect();

        let mut entity_sections = [
            ("Components", components),
            ("Interfaces", interfaces),
            ("States", states),
            ("Operations", operations),
            ("Flows", flows),
            ("Requirements", requirements),
            ("Measures", measures),
        ];
        let mut targets = Vec::new();
        for rows in entity_sections
            .iter_mut()
            .map(|(_, rows)| rows)
            .chain([&mut rationale_items])
        {
            targets.extend(rows.extract_if(.., |item| item.root));
        }
        let (root_rules, others): (Vec<_>, Vec<_>) = invariants
            .into_iter()
            .partition(|inv| root_set.contains(inv.key));
        let (invariants, inherited): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|inv| self.direct_invariants.contains(inv.key));
        let has_anchors_or_behavior = !anchors.related_anchors.is_empty()
            || !unresolved_visible.is_empty()
            || !snippet_views.is_empty()
            || entity_sections.iter().any(|(_, items)| !items.is_empty());

        let omitted_footer = format_omitted_footer(self);

        let mut tpl = InspectTemplate {
            compact: false,
            compile_errors: &self.compile_errors,
            title,
            targets,
            root_rules,
            inherited,
            empty_entities: visible_entities.is_empty(),
            must_not_violate_boundaries,
            must_not_violate_effects,
            invariants,
            anchors,
            has_anchors_or_behavior,
            unresolved_anchors: unresolved_visible,
            anchor_legend,
            snippets: snippet_views,
            entity_sections,
            rationale_items,
            tradeoff_blocks,
            callee_gates,
            omitted_footer,
        };
        let mut rendered = tpl.render().expect("inspect.md template rendering");
        if self.budget.clamp(&rendered).1 {
            tpl.compact = true;
            rendered = tpl.render().expect("inspect.md template rendering");
        }
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
}

fn append_refs(details: &mut Vec<String>, name: &str, refs: &[impl Display]) {
    if !refs.is_empty() {
        details.push(format!("`{name}`: {}", code_list(refs)));
    }
}

fn format_step(step: &Step) -> String {
    let mut line = match &step.target {
        StepTarget::Prose(text) => text.clone(),
        StepTarget::Operation(op) => format!("`{op}`"),
        StepTarget::Component(component) => format!("`{component}`"),
        StepTarget::Flow(flow) => format!("`{flow}`"),
    };
    if let Some(action) = &step.action {
        let _ = write!(line, " — {action}");
    }
    if let Some(handler) = &step.on_error {
        let _ = write!(line, " (`on_error`: `{}`)", handler.entity_key());
    }
    line
}

fn format_omitted_footer(env: &ContextEnvelope) -> Option<String> {
    if !env.omitted.is_empty() {
        let summary: Vec<String> = env
            .omitted
            .iter()
            .map(|o| format!("{} {}", o.count, o.kind))
            .collect();
        return Some(format!(
            "Omitted: {} — pass `--max-tokens 0` to expand.",
            summary.join(", ")
        ));
    }
    if env.truncated
        && let Some(max_tokens) = env.budget.limit()
    {
        return Some(format!(
            "Truncated to `--max-tokens {max_tokens}` — pass `--max-tokens 0` to expand."
        ));
    }
    None
}

fn anchor_span(location: &ResolvedAnchor) -> String {
    let ResolvedAnchor {
        anchor,
        file,
        start_line,
        end_line,
        ..
    } = location;
    if anchor
        .strip_prefix(file)
        .is_some_and(|suffix| suffix.starts_with('#'))
    {
        if start_line == end_line {
            format!("line {start_line}")
        } else {
            format!("lines {start_line}-{end_line}")
        }
    } else {
        format!("`{file}:{start_line}-{end_line}`")
    }
}

fn collect_bindings<'a>(
    env: &'a ContextEnvelope,
    excluded: &BTreeSet<&EntityKey>,
) -> AnchorViews<'a> {
    let roots: BTreeSet<_> = env.roots.iter().collect();
    let locations = env
        .resolved_anchors
        .iter()
        .filter(|a| !excluded.contains(&a.entity))
        .map(|a| ((&a.entity, a.anchor.clone(), a.purpose.as_deref()), a))
        .into_group_map();
    // A symbol or label can have both roles, with different purposes. The lock
    // records accepted bindings and cannot tell us their roles in a draft.
    let resolve = |key: &'a EntityKey, target: &'a SourceAnchor| {
        let name = match target {
            SourceAnchor::File(_) => return None,
            SourceAnchor::Label(label) => format!("@ael-label {}", label.tag),
            SourceAnchor::Symbol(symbol) => symbol.to_string(),
        };
        locations.get(&(key, name, target.purpose()))
    };

    let mut code = BTreeMap::new();
    let mut evidence = BTreeMap::new();
    let hide_purposes = env
        .omitted
        .iter()
        .any(|o| o.kind == super::budget::VERIFIER_PURPOSES);
    for (key, binding) in &env.impl_bindings {
        if excluded.contains(key) {
            continue;
        }
        let is_root = roots.contains(key);
        for target in &binding.code {
            let Some(matches) = resolve(key, target) else {
                continue;
            };
            for &a in matches {
                let rank = match a.locked {
                    Some(AnchorLockKind::Signature) => 0,
                    Some(AnchorLockKind::Label) => 1,
                    None => 2,
                    Some(AnchorLockKind::Verifier) => continue,
                };
                let position = (
                    !is_root,
                    rank,
                    &a.file,
                    a.start_line,
                    &a.anchor,
                    a.end_line,
                    key,
                );
                let row = code.entry(position).or_insert_with(|| AnchorRowView {
                    location: a,
                    badges: AnchorBadges {
                        locked: a.locked,
                        dirty: a.dirty,
                    },
                    purposes: BTreeSet::new(),
                });
                if let Some(purpose) = target.purpose() {
                    row.purposes.insert(purpose);
                }
            }
        }

        let tier = if is_root {
            1
        } else if env.direct_invariants.contains(key) {
            2
        } else {
            3
        };
        for verifier in &binding.verified_by {
            // Keep each resolved label location. File bindings and unresolved
            // symbols still carry a claim, even without a source span.
            let mut record = |anchor: Option<&'a ResolvedAnchor>| {
                let loc = anchor.map(|a| (&a.file, a.start_line, a.end_line));
                let group = evidence
                    .entry((verifier.to_string(), loc))
                    .or_insert_with(|| VerifierView {
                        target: verifier,
                        location: anchor,
                        badges: AnchorBadges::default(),
                        best_tier: tier,
                        claims: BTreeSet::new(),
                    });
                group.best_tier = group.best_tier.min(tier);
                group
                    .claims
                    .insert((key, verifier.purpose().filter(|_| !hide_purposes)));
                if let Some(a) = anchor {
                    group.badges.locked = a.locked.or(group.badges.locked);
                    group.badges.dirty |= a.dirty;
                }
            };
            let mut matches = resolve(key, verifier)
                .into_iter()
                .flatten()
                .copied()
                .filter(|a| a.locked != Some(AnchorLockKind::Signature))
                .peekable();
            if matches.peek().is_none() {
                record(None);
            }
            for anchor in matches {
                record(Some(anchor));
            }
        }
    }

    let mut related_anchors: Vec<_> = code.into_values().collect();
    let mut verifiers: Vec<_> = evidence
        .into_values()
        .sorted_by_key(|v| v.best_tier)
        .collect();
    let (related_anchors_omitted, verifiers_omitted) = if env.budget.limit().is_some() {
        (
            cap_rows(&mut related_anchors, MAX_RELATED_ANCHORS_FINITE),
            cap_rows(&mut verifiers, MAX_VERIFIERS_FINITE),
        )
    } else {
        (0, 0)
    };
    // Drop optional code explanations before displacing claims or test evidence.
    let mut purposes_omitted = 0;
    if env.truncated {
        for row in &mut related_anchors {
            purposes_omitted += row.purposes.len();
            row.purposes.clear();
        }
    }
    AnchorViews {
        related_anchors,
        related_anchors_omitted,
        purposes_omitted,
        verifiers,
        verifiers_omitted,
    }
}

fn cap_rows<T>(rows: &mut Vec<T>, limit: usize) -> usize {
    let omitted = rows.len().saturating_sub(limit);
    rows.truncate(limit);
    omitted
}

fn append_extra_fields(extra: &BTreeMap<String, Value>, skip_keys: &[&str], out: &mut Vec<String>) {
    for (k, v) in extra {
        if skip_keys.contains(&k.as_str()) {
            continue;
        }
        let formatted = format_extra_value(v);
        if !formatted.is_empty() {
            out.push(format!("`{k}`: {formatted}"));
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
    compact: bool,
    targets: Vec<EntitySectionItem>,
    root_rules: Vec<InvariantRowView<'a>>,
    inherited: Vec<InvariantRowView<'a>>,
    compile_errors: &'a [String],
    title: String,
    empty_entities: bool,
    must_not_violate_boundaries: Vec<String>,
    must_not_violate_effects: Vec<String>,
    invariants: Vec<InvariantRowView<'a>>,
    anchors: AnchorViews<'a>,
    has_anchors_or_behavior: bool,
    unresolved_anchors: Vec<&'a UnresolvedAnchor>,
    anchor_legend: Option<String>,
    snippets: Vec<SnippetView<'a>>,
    entity_sections: [(&'static str, Vec<EntitySectionItem>); 7],
    rationale_items: Vec<EntitySectionItem>,
    tradeoff_blocks: Vec<String>,
    callee_gates: Vec<String>,
    omitted_footer: Option<String>,
}

struct InvariantRowView<'a> {
    key: &'a EntityKey,
    category: String,
    statement: &'a str,
    details: Vec<String>,
}

struct AnchorViews<'a> {
    related_anchors: Vec<AnchorRowView<'a>>,
    related_anchors_omitted: usize,
    purposes_omitted: usize,
    verifiers: Vec<VerifierView<'a>>,
    verifiers_omitted: usize,
}

struct VerifierView<'a> {
    target: &'a SourceAnchor,
    location: Option<&'a ResolvedAnchor>,
    badges: AnchorBadges,
    best_tier: u8,
    claims: BTreeSet<(&'a EntityKey, Option<&'a str>)>,
}

struct AnchorRowView<'a> {
    location: &'a ResolvedAnchor,
    badges: AnchorBadges,
    purposes: BTreeSet<&'a str>,
}

#[derive(Default)]
struct AnchorBadges {
    locked: Option<AnchorLockKind>,
    dirty: bool,
}

impl Display for AnchorBadges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(kind) = self.locked {
            write!(f, " [LOCKED: {kind}]")?;
        }
        if self.dirty {
            f.write_str(" [DIRTY]")?;
        }
        Ok(())
    }
}

struct SnippetView<'a> {
    anchor: &'a str,
    file: &'a str,
    start_line: usize,
    end_line: usize,
    truncated: bool,
    lang: &'static str,
    body: &'a str,
}

struct EntitySectionItem {
    flow: bool,
    root: bool,
    headline: String,
    details: Vec<String>,
}
