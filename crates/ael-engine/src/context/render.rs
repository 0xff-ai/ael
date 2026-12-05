//! Self-contained Askama Markdown renderer on [`ContextEnvelope`].

use std::collections::{BTreeMap, BTreeSet};

use ael_model::{
    ComponentForbid, ComponentUse, ConfigGateSpec, Entity, EntityKey, EntityKind, StepTarget,
};
use askama::Template;
use serde_json::Value;

use crate::context::{
    AnchorLockKind, CodeSnippet, ContextEnvelope, EntityConfigGate, OperationFootprint,
    ResolvedAnchor, UnresolvedAnchor,
};
use crate::render::{
    code_fence_lang, code_list, format_bound_inline, format_component_forbid_inline,
    format_component_use_inline, format_config_gates, format_direct_and_transitive,
    format_measure_bound_inline, render_tradeoff_item,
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

    /// Count how many out-of-file anchors and verifiers are capped under a finite budget
    /// so `apply_budget` can record exact entries in [`ContextEnvelope::omitted`].
    pub(crate) fn capped_section_counts(&self) -> (usize, usize) {
        if self.budget.limit().is_none() {
            return (0, 0);
        }
        let related_count = self
            .resolved_anchors
            .iter()
            .filter(|a| a.locked != Some(AnchorLockKind::Verifier))
            .count();
        let related_omitted = related_count.saturating_sub(MAX_RELATED_ANCHORS_FINITE);

        let verify_total = collect_verifiers(self, &BTreeSet::new()).len();
        let verifiers_omitted = verify_total.saturating_sub(MAX_VERIFIERS_FINITE);
        (related_omitted, verifiers_omitted)
    }

    /// Zero-clone Markdown render over a filtered view of `self` (used by binary-search budgeting).
    pub(crate) fn render_markdown_view(
        &self,
        snippets: &[CodeSnippet],
        excluded_entities: &BTreeSet<&EntityKey>,
    ) -> String {
        let is_included = |key: &EntityKey| !excluded_entities.contains(key);
        let finite_budget = self.budget.limit().is_some();
        let root_set: BTreeSet<&EntityKey> = self.roots.iter().collect();

        let title = if self.roots.is_empty() {
            "no match".to_string()
        } else {
            self.roots
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };

        let visible_entities: Vec<&Entity> = self
            .entities
            .iter()
            .filter(|e| is_included(&e.key))
            .collect();

        let resolved_visible: Vec<&ResolvedAnchor> = self
            .resolved_anchors
            .iter()
            .filter(|a| is_included(&a.entity))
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
        let mut rendered_gate_entities: BTreeSet<&EntityKey> = BTreeSet::new();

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
            if let Some(op) = e.as_operation()
                && !op.effects.forbids.is_empty()
            {
                let effs: Vec<&str> = op.effects.forbids.iter().map(AsRef::as_ref).collect();
                must_not_violate_effects.push(format!(
                    "`{}` forbids effects: [{}]",
                    e.key,
                    effs.join(", ")
                ));
                emitted_effect_entities.insert(&e.key);
            } else if let Some(flow) = e.as_flow()
                && !flow.effects.forbids.is_empty()
            {
                let effs: Vec<&str> = flow.effects.forbids.iter().map(AsRef::as_ref).collect();
                must_not_violate_effects.push(format!(
                    "`{}` forbids effects: [{}]",
                    e.key,
                    effs.join(", ")
                ));
                emitted_effect_entities.insert(&e.key);
            }
        }
        for (flow_key, forbids) in &self.enforced_flow_forbids {
            if emitted_effect_entities.contains(flow_key) || forbids.is_empty() {
                continue;
            }
            let effs: Vec<&str> = forbids.iter().map(AsRef::as_ref).collect();
            must_not_violate_effects.push(format!(
                "`{flow_key}` forbids effects: [{}]",
                effs.join(", ")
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
                let mut details = Vec::new();
                if let Some(bounds) = self.entity_bounds.get(&e.key)
                    && !bounds.is_empty()
                {
                    let formatted: Vec<_> = bounds
                        .iter()
                        .map(|b| format_bound_inline(b, false))
                        .collect();
                    details.push(format!("`bounds`: {}", formatted.join(", ")));
                }
                if let Some(gates) = gates_by_entity.get(&e.key)
                    && !gates.is_empty()
                {
                    rendered_gate_entities.insert(&e.key);
                    details.push(format!("`when`: {}", format_config_gates(gates)));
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

        // 2. Verify after editing: deduplicated verifiers across visible entities.
        let all_verifiers = collect_verifiers(self, excluded_entities);
        let verifiers_omitted = if finite_budget {
            all_verifiers.len().saturating_sub(MAX_VERIFIERS_FINITE)
        } else {
            0
        };
        let verifiers: Vec<VerifierView> = if finite_budget {
            all_verifiers
                .into_iter()
                .take(MAX_VERIFIERS_FINITE)
                .collect()
        } else {
            all_verifiers
        };

        // 3. Anchors & behavior: related anchors, capped at 5 under a finite budget.
        let mut related_raw: Vec<&ResolvedAnchor> = resolved_visible
            .iter()
            .copied()
            .filter(|a| a.locked != Some(AnchorLockKind::Verifier))
            .collect();
        related_raw.sort_by_key(|a| {
            let root_rank = u8::from(!root_set.contains(&a.entity));
            let lock_rank = match a.locked {
                Some(AnchorLockKind::Signature) => 0u8,
                Some(AnchorLockKind::Label) => 1,
                None => 2,
                Some(AnchorLockKind::Verifier) => 3,
            };
            (root_rank, lock_rank, &a.file, a.start_line, &a.anchor)
        });
        let related_anchors_omitted = if finite_budget {
            related_raw.len().saturating_sub(MAX_RELATED_ANCHORS_FINITE)
        } else {
            0
        };
        let related_anchors: Vec<AnchorRowView<'_>> = if finite_budget {
            related_raw
                .into_iter()
                .take(MAX_RELATED_ANCHORS_FINITE)
                .map(AnchorRowView::from_anchor)
                .collect()
        } else {
            related_raw
                .into_iter()
                .map(AnchorRowView::from_anchor)
                .collect()
        };

        let shown_has_locked =
            related_anchors.iter().any(|a| a.has_locked) || verifiers.iter().any(|c| c.has_locked);
        let shown_has_dirty = related_anchors.iter().any(|a| a.has_dirty);
        let anchor_legend = (shown_has_locked || shown_has_dirty).then(|| {
            let mut parts = Vec::new();
            if shown_has_locked {
                parts.push(
                    "`[LOCKED: signature|verifier|label]` = recorded in `.ael/ael.lock`; a change fails `ael check` until an architect runs `ael lock`",
                );
            }
            if shown_has_dirty {
                parts.push("`[DIRTY]` = modified vs `HEAD`");
            }
            parts.join("; ")
        });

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
                let mut details = Vec::new();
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
                            let uses: Vec<_> =
                                deps.uses.iter().map(|u| u.target.to_string()).collect();
                            details.push(format!("`uses`: {}", uses.join(", ")));
                        }
                    }
                    if !deps.forbids.is_empty() && !is_root {
                        let forbids: Vec<_> =
                            deps.forbids.iter().map(|f| f.target.to_string()).collect();
                        details.push(format!("`forbids`: {}", forbids.join(", ")));
                    }
                }
                append_extra_fields(&cmp.extra, &[], &mut details);
                EntitySectionItem {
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
                let mut details = Vec::new();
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
                    if !spec.preserves.is_empty() {
                        details.push(format!("`preserves`: {}", code_list(&spec.preserves)));
                    }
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
                    let anchors: Vec<_> = bind.code.iter().map(ToString::to_string).collect();
                    details.push(format!("`anchors`: {}", anchors.join(", ")));
                }
                append_extra_fields(&iface.extra, &["protocol"], &mut details);
                EntitySectionItem {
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
                let mut details = Vec::new();
                if let Some(spec) = st.as_state() {
                    if !spec.phases.is_empty() {
                        details.push(format!("`phases`: [{}]", spec.phases.join(", ")));
                    }
                    for t in &spec.transitions {
                        let via: Vec<_> = t.via.iter().map(ToString::to_string).collect();
                        let condition = t
                            .condition
                            .as_deref()
                            .map(|c| format!(" [when: {c}]"))
                            .unwrap_or_default();
                        details.push(format!(
                            "`{} -> {}` via [{}]{condition}",
                            t.from,
                            t.to,
                            via.join(", ")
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
            .filter(|e| e.key.kind == EntityKind::Operation)
            .map(|op| {
                let mut details = Vec::new();
                if let Some(spec) = op.as_operation() {
                    if !spec.pre.is_empty() {
                        details.push(format!("`pre`: {}", spec.pre.join("; ")));
                    }
                    if !spec.post.is_empty() {
                        details.push(format!("`post`: {}", spec.post.join("; ")));
                    }
                    if !spec.effects.forbids.is_empty() {
                        let effs: Vec<&str> =
                            spec.effects.forbids.iter().map(AsRef::as_ref).collect();
                        details.push(format!("`effects.forbids`: [{}]", effs.join(", ")));
                    }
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
                    if !fp.config_gates.is_empty() {
                        rendered_gate_entities.insert(&op.key);
                        details.push(format!("`when`: {}", format_config_gates(&fp.config_gates)));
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
                if let Some(spec) = op.as_operation() {
                    for (k, desc) in &spec.errors {
                        details.push(format!("`error.{k}`: {desc}"));
                    }
                }
                append_extra_fields(&op.extra, &[], &mut details);
                EntitySectionItem {
                    headline: format!("`{}` — {}", op.key, op.headline().unwrap_or("")),
                    details,
                }
            })
            .collect();

        // Flows.
        let flows: Vec<EntitySectionItem> = visible_entities
            .iter()
            .copied()
            .filter(|e| e.key.kind == EntityKind::Flow)
            .filter_map(|flow| {
                let spec = flow.as_flow()?;
                let mut details = Vec::new();
                if !spec.effects.forbids.is_empty() {
                    let effs: Vec<&str> = spec.effects.forbids.iter().map(AsRef::as_ref).collect();
                    details.push(format!("`effects.forbids`: [{}]", effs.join(", ")));
                }
                if let Some(gates) = gates_by_entity.get(&flow.key)
                    && !gates.is_empty()
                {
                    rendered_gate_entities.insert(&flow.key);
                    details.push(format!("`when`: {}", format_config_gates(gates)));
                }
                for step in &spec.steps {
                    match &step.target {
                        StepTarget::Prose(s) => details.push(s.clone()),
                        other => {
                            if let Some(k) = other.entity_key() {
                                if let Some(action) = step.action.as_deref()
                                    && !action.is_empty()
                                {
                                    details.push(format!("`{k}` — {action}"));
                                } else {
                                    details.push(format!("`{k}`"));
                                }
                            }
                        }
                    }
                }
                append_extra_fields(&flow.extra, &[], &mut details);
                Some(EntitySectionItem {
                    headline: format!("`{}` [{}]", flow.key, spec.mode),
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
                let mut details = Vec::new();
                if let Some(priority) = req.extra.get("priority") {
                    let val = format_extra_value(priority);
                    if !val.is_empty() {
                        details.push(format!("`priority`: {val}"));
                    }
                }
                if let Some(rationale) = req.rationale.as_deref()
                    && !rationale.is_empty()
                {
                    details.push(format!("`rationale`: {rationale}"));
                }
                if let Some(bounds) = self.entity_bounds.get(&req.key)
                    && !bounds.is_empty()
                {
                    let formatted: Vec<_> = bounds
                        .iter()
                        .map(|b| format_bound_inline(b, false))
                        .collect();
                    details.push(format!("`bounds`: {}", formatted.join(", ")));
                }
                append_extra_fields(&req.extra, &["priority"], &mut details);
                EntitySectionItem {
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
                let mut details = Vec::new();
                if let Some(bounds) = self.measure_bounds.get(&msr.key)
                    && !bounds.is_empty()
                {
                    let formatted: Vec<_> =
                        bounds.iter().map(format_measure_bound_inline).collect();
                    details.push(format!("`bounds`: {}", formatted.join(", ")));
                }
                append_extra_fields(&msr.extra, &[], &mut details);
                Some(EntitySectionItem {
                    headline: format!("`{}`{unit_tag} — {}", msr.key, msr.headline().unwrap_or("")),
                    details,
                })
            })
            .collect();

        // 4. Rationale: Decisions, Assumptions, Configs, Tradeoffs, remaining gates.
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
        let rationale_items: Vec<EntitySectionItem> = reasoning_entities
            .iter()
            .copied()
            .map(|item| {
                let mut details = Vec::new();
                if let Some(asm) = item.as_assumption()
                    && !asm.if_broken.is_empty()
                {
                    details.push(format!("`if_broken`: {}", asm.if_broken));
                }
                if let Some(dec) = item.as_decision() {
                    if let Some(rationale) = item.rationale.as_deref()
                        && !rationale.is_empty()
                    {
                        details.push(format!("`rationale`: {rationale}"));
                    }
                    if !dec.rejected_alternatives.is_empty() {
                        let rejected: Vec<String> = dec
                            .rejected_alternatives
                            .iter()
                            .map(|(alt, why)| format!("`{alt}`: {why}"))
                            .collect();
                        details.push(format!("`rejected_alternatives`: {}", rejected.join("; ")));
                    }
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
                    if let Some(desc) = item.description.as_deref()
                        && let Some(first_line) =
                            desc.lines().map(str::trim).find(|l| !l.is_empty())
                    {
                        details.push(format!("`description`: {first_line}"));
                    }
                }
                if let Some(gates) = gates_by_entity.get(&item.key)
                    && !gates.is_empty()
                {
                    details.push(format!("`when`: {}", format_config_gates(gates)));
                }
                append_extra_fields(&item.extra, &[], &mut details);
                EntitySectionItem {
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

        let remaining_gates: Vec<String> = self
            .config_gates
            .iter()
            .filter(|entry| {
                is_included(&entry.entity)
                    && !rendered_gate_entities.contains(&entry.entity)
                    && !reasoning_entities
                        .iter()
                        .any(|item| item.key == entry.entity)
            })
            .map(|entry: &EntityConfigGate| {
                format!(
                    "`{}` `when`: {}",
                    entry.entity,
                    format_config_gates(&entry.gates)
                )
            })
            .collect();

        let entity_sections = [
            ("Components", components),
            ("Interfaces", interfaces),
            ("States", states),
            ("Operations", operations),
            ("Flows", flows),
            ("Requirements", requirements),
            ("Measures", measures),
        ];
        let has_anchors_or_behavior = !related_anchors.is_empty()
            || !unresolved_visible.is_empty()
            || !snippet_views.is_empty()
            || entity_sections.iter().any(|(_, items)| !items.is_empty());

        let omitted_footer = format_omitted_footer(self);

        let tpl = InspectTemplate {
            compile_errors: &self.compile_errors,
            title,
            empty_entities: visible_entities.is_empty(),
            must_not_violate_boundaries,
            must_not_violate_effects,
            invariants,
            verifiers,
            verifiers_omitted,
            has_anchors_or_behavior,
            related_anchors,
            related_anchors_omitted,
            unresolved_anchors: unresolved_visible,
            anchor_legend,
            snippets: snippet_views,
            entity_sections,
            rationale_items,
            tradeoff_blocks,
            remaining_gates,
            omitted_footer,
        };
        let mut rendered = tpl.render().expect("inspect.md template rendering");
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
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

fn collect_verifiers(env: &ContextEnvelope, excluded: &BTreeSet<&EntityKey>) -> Vec<VerifierView> {
    // Key by (verifier target string, resolved file) so labels resolved in multiple scopes preserve
    // their distinct file locations.
    struct Acc {
        loc: Option<String>,
        locked: Option<AnchorLockKind>,
        dirty: bool,
        best_tier: u8,
        entities: BTreeSet<String>,
    }

    let root_set: BTreeSet<&EntityKey> = env.roots.iter().collect();

    // Index ALL resolved verifier/label anchors by (entity, anchor) so multi-location labels stay intact.
    let mut resolved_lookup: BTreeMap<(&EntityKey, &str), Vec<&ResolvedAnchor>> = BTreeMap::new();
    for a in &env.resolved_anchors {
        if !excluded.contains(&a.entity) {
            resolved_lookup
                .entry((&a.entity, a.anchor.as_str()))
                .or_default()
                .push(a);
        }
    }

    let mut by_key: BTreeMap<(String, String), Acc> = BTreeMap::new();

    for entity in &env.entities {
        if excluded.contains(&entity.key) {
            continue;
        }
        let Some(bind) = env.impl_bindings.get(&entity.key) else {
            continue;
        };
        let entity_tier: u8 = if root_set.contains(&entity.key) {
            1
        } else if env.direct_invariants.contains(&entity.key) {
            2
        } else {
            3
        };

        for verifier in bind.verifier_anchors() {
            let target_key = format!("{}:{}", verifier.kind, verifier.target);
            let lookup_name = if verifier.kind == ael_model::VerifierKind::Label {
                format!("@ael-label {}", verifier.target)
            } else {
                verifier.target.clone()
            };

            if let Some(matches) = resolved_lookup.get(&(&entity.key, lookup_name.as_str())) {
                for ra in matches {
                    let tier = entity_tier;
                    let dedup_key = (target_key.clone(), ra.file.clone());
                    let entry = by_key.entry(dedup_key).or_insert_with(|| Acc {
                        loc: Some(format!("{}:{}-{}", ra.file, ra.start_line, ra.end_line)),
                        locked: ra.locked,
                        dirty: ra.dirty,
                        best_tier: tier,
                        entities: BTreeSet::new(),
                    });
                    entry.best_tier = entry.best_tier.min(tier);
                    entry.entities.insert(format!("`{}`", entity.key));
                    if ra.locked.is_some() {
                        entry.locked = ra.locked;
                    }
                    entry.dirty |= ra.dirty;
                }
            } else {
                let file_str = if verifier.kind == ael_model::VerifierKind::File {
                    verifier.target.clone()
                } else {
                    String::new()
                };
                let tier = entity_tier;
                let dedup_key = (target_key.clone(), file_str.clone());
                let entry = by_key.entry(dedup_key).or_insert_with(|| Acc {
                    loc: (!file_str.is_empty()).then_some(file_str),
                    locked: None,
                    dirty: false,
                    best_tier: tier,
                    entities: BTreeSet::new(),
                });
                entry.best_tier = entry.best_tier.min(tier);
                entry.entities.insert(format!("`{}`", entity.key));
            }
        }
    }

    let mut ranked: Vec<(u8, String, Option<String>, VerifierView)> = by_key
        .into_iter()
        .map(|((target, _), acc)| {
            let mut badges = String::new();
            if let Some(kind) = acc.locked {
                badges.push_str(&format!(" [LOCKED: {kind}]"));
            }
            if acc.dirty {
                badges.push_str(" [DIRTY]");
            }
            let view = VerifierView {
                target: target.clone(),
                loc: acc.loc.clone(),
                badges,
                has_locked: acc.locked.is_some(),
                entities: acc.entities.into_iter().collect::<Vec<_>>().join(", "),
            };
            (acc.best_tier, target, acc.loc, view)
        })
        .collect();
    ranked.sort_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
    ranked.into_iter().map(|(_, _, _, view)| view).collect()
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
            .collect::<Vec<_>>()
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
    compile_errors: &'a [String],
    title: String,
    empty_entities: bool,
    must_not_violate_boundaries: Vec<String>,
    must_not_violate_effects: Vec<String>,
    invariants: Vec<InvariantRowView<'a>>,
    verifiers: Vec<VerifierView>,
    verifiers_omitted: usize,
    has_anchors_or_behavior: bool,
    related_anchors: Vec<AnchorRowView<'a>>,
    related_anchors_omitted: usize,
    unresolved_anchors: Vec<&'a UnresolvedAnchor>,
    anchor_legend: Option<String>,
    snippets: Vec<SnippetView<'a>>,
    entity_sections: [(&'static str, Vec<EntitySectionItem>); 7],
    rationale_items: Vec<EntitySectionItem>,
    tradeoff_blocks: Vec<String>,
    remaining_gates: Vec<String>,
    omitted_footer: Option<String>,
}

struct InvariantRowView<'a> {
    key: &'a EntityKey,
    category: String,
    statement: &'a str,
    details: Vec<String>,
}

struct VerifierView {
    target: String,
    loc: Option<String>,
    badges: String,
    has_locked: bool,
    entities: String,
}

struct AnchorRowView<'a> {
    anchor: &'a str,
    entity: &'a EntityKey,
    file: &'a str,
    start_line: usize,
    end_line: usize,
    badges: String,
    has_locked: bool,
    has_dirty: bool,
}

impl<'a> AnchorRowView<'a> {
    fn from_anchor(a: &'a ResolvedAnchor) -> Self {
        let mut badges = String::new();
        if let Some(kind) = a.locked {
            badges.push_str(&format!(" [LOCKED: {kind}]"));
        }
        if a.dirty {
            badges.push_str(" [DIRTY]");
        }
        Self {
            anchor: &a.anchor,
            entity: &a.entity,
            file: &a.file,
            start_line: a.start_line,
            end_line: a.end_line,
            badges,
            has_locked: a.locked.is_some(),
            has_dirty: a.dirty,
        }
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
    headline: String,
    details: Vec<String>,
}
