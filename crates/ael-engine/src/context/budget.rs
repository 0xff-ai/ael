//! Priority-ordered, distance-ranked binary-search token budgeting, omission tracking, and
//! deterministic clamping on [`ContextEnvelope`] and [`TokenBudget`].

use std::collections::BTreeSet;

use ael_model::{EntityKey, EntityKind, Graph};

use crate::context::{CodeSnippet, ContextEnvelope, OmittedSection, TokenBudget};

impl ContextEnvelope {
    /// Enforce `budget` on this envelope by shedding distance-2 non-seed entities and rationale
    /// before local locus context or explicitly requested snippets, converging with the exact
    /// rendered omission footer so tight budgets never accidentally hard-clamp off the footer.
    pub fn apply_budget(
        &mut self,
        graph: &Graph,
        root_keys: &BTreeSet<EntityKey>,
        budget: TokenBudget,
    ) {
        self.omitted.clear();
        let initial_md = self.render_markdown_unclamped();
        let initial_tokens = TokenBudget::estimate(&initial_md);
        let Some(max_tokens) = budget.limit() else {
            self.estimated_tokens = initial_tokens;
            self.truncated = false;
            self.hard_clamped = false;
            return;
        };

        let mut dropped_rationale_count = 0usize;
        let mut dropped_snippets_count = 0usize;
        let mut dropped_entities_count = 0usize;

        let root_decisions: BTreeSet<EntityKey> = root_keys
            .iter()
            .flat_map(|k| graph.decisions_for(k))
            .map(|d| d.key)
            .collect();

        // Reserve up to ~32 tokens (~128 chars) for the final `Omitted: ...` footer during initial
        // shedding, then converge against the actual populated `self.omitted` ledger.
        let mut was_over = initial_tokens > max_tokens;
        self.truncated = was_over;

        for pass in 0..4usize {
            let current_tokens = TokenBudget::estimate(&self.render_markdown_unclamped());
            if current_tokens <= max_tokens {
                break;
            }
            was_over = true;
            self.truncated = true;
            // On pass 0 leave a small buffer for the omission ledger that is populated at the end
            // of the pass; on refinement passes `self.omitted` is already rendered accurately.
            let target_tokens = if pass == 0 && max_tokens > 48 {
                max_tokens - 32
            } else {
                max_tokens
            };

            // 1. Shed non-seed rationale (distance 2 first, then distance 1 non-root rationale).
            dropped_rationale_count +=
                self.shed_non_seed_rationale(graph, root_keys, &root_decisions, target_tokens);

            // 2. Shed lower-priority non-root Phase A entities (distance 2 before distance 1,
            //    never dropping root entities or direct invariants/constraints) before shrinking
            //    explicitly requested local snippets.
            if TokenBudget::estimate(&self.render_markdown_unclamped()) > target_tokens {
                dropped_entities_count += self.budget_entities_phase(
                    graph,
                    root_keys,
                    &root_decisions,
                    target_tokens,
                    false,
                );
            }

            // 3. If still over budget, shrink/shed inline snippets via binary search.
            if TokenBudget::estimate(&self.render_markdown_unclamped()) > target_tokens
                && !self.snippets.is_empty()
            {
                let before_snips = self.snippets.len();
                self.budget_snippets(target_tokens);
                dropped_snippets_count += before_snips.saturating_sub(self.snippets.len());
            }

            // 4. If still over budget, shed Phase B root-owned entities (Flow -> State -> non-root
            //    Component) while keeping root entities, invariants/constraints, and root
            //    decisions.
            if TokenBudget::estimate(&self.render_markdown_unclamped()) > target_tokens {
                dropped_entities_count += self.budget_entities_phase(
                    graph,
                    root_keys,
                    &root_decisions,
                    target_tokens,
                    true,
                );
            }

            self.rebuild_omitted_ledger(
                dropped_rationale_count,
                dropped_snippets_count,
                dropped_entities_count,
            );
        }

        self.rebuild_omitted_ledger(
            dropped_rationale_count,
            dropped_snippets_count,
            dropped_entities_count,
        );
        self.truncated = was_over;

        // If the final capped-section footer (from related anchors or verifiers) pushed an otherwise
        // non-truncated render slightly over budget, do one final shed pass with the real footer.
        if TokenBudget::estimate(&self.render_markdown_unclamped()) > max_tokens {
            self.truncated = true;
            dropped_rationale_count +=
                self.shed_non_seed_rationale(graph, root_keys, &root_decisions, max_tokens);
            if TokenBudget::estimate(&self.render_markdown_unclamped()) > max_tokens {
                dropped_entities_count += self.budget_entities_phase(
                    graph,
                    root_keys,
                    &root_decisions,
                    max_tokens,
                    false,
                );
            }
            if TokenBudget::estimate(&self.render_markdown_unclamped()) > max_tokens {
                dropped_entities_count +=
                    self.budget_entities_phase(graph, root_keys, &root_decisions, max_tokens, true);
            }
            self.rebuild_omitted_ledger(
                dropped_rationale_count,
                dropped_snippets_count,
                dropped_entities_count,
            );
        }

        let raw = self.render_markdown_unclamped();
        let (final_md, clamped) = self.budget.clamp(&raw);
        self.hard_clamped = clamped;
        self.estimated_tokens = TokenBudget::estimate(&final_md);
    }

    fn rebuild_omitted_ledger(
        &mut self,
        dropped_rationale_count: usize,
        dropped_snippets_count: usize,
        dropped_entities_count: usize,
    ) {
        let (related_omitted, verifiers_omitted) = self.capped_section_counts();
        self.omitted = [
            ("related anchors", related_omitted, "--max-tokens 0"),
            ("verifiers", verifiers_omitted, "--max-tokens 0"),
            (
                "rationale entities",
                dropped_rationale_count,
                "--max-tokens 0",
            ),
            (
                "snippets",
                dropped_snippets_count,
                "--max-tokens 0 --snippets",
            ),
            ("context entities", dropped_entities_count, "--max-tokens 0"),
        ]
        .into_iter()
        .filter(|&(_, count, _)| count > 0)
        .map(|(kind, count, retrieve)| OmittedSection {
            kind: kind.to_owned(),
            count,
            retrieve: retrieve.to_owned(),
        })
        .collect();
    }

    fn shed_non_seed_rationale(
        &mut self,
        graph: &Graph,
        root_keys: &BTreeSet<EntityKey>,
        root_decisions: &BTreeSet<EntityKey>,
        max_tokens: usize,
    ) -> usize {
        let is_root_protected = |key: &EntityKey| -> bool {
            root_keys.contains(key)
                || root_decisions.contains(key)
                || graph
                    .owning_component(key)
                    .is_some_and(|owner| root_keys.contains(&owner))
        };
        let mut dropped = BTreeSet::new();
        for dist_band in [2u8, 1u8] {
            for target_kind in [
                EntityKind::Tradeoff,
                EntityKind::Assumption,
                EntityKind::Decision,
            ] {
                let removable: Vec<EntityKey> = self
                    .entities
                    .iter()
                    .rev()
                    .filter(|e| {
                        let d = self.entity_distance.get(&e.key).copied().unwrap_or(2);
                        e.key.kind == target_kind
                            && d >= dist_band
                            && !dropped.contains(&e.key)
                            && !is_root_protected(&e.key)
                    })
                    .map(|e| e.key.clone())
                    .collect();
                if removable.is_empty() {
                    continue;
                }
                if self.tokens_excluding(&dropped, &removable) > max_tokens {
                    dropped.extend(removable);
                    continue;
                }
                let mut lo = 1usize;
                let mut hi = removable.len();
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    if self.tokens_excluding(&dropped, &removable[..mid]) <= max_tokens {
                        hi = mid;
                    } else {
                        lo = mid + 1;
                    }
                }
                dropped.extend(removable.into_iter().take(lo));
                let count = dropped.len();
                self.prune_dropped_entities(&dropped);
                return count;
            }
        }
        let count = dropped.len();
        self.prune_dropped_entities(&dropped);
        count
    }

    fn budget_snippets(&mut self, max_tokens: usize) {
        let empty_excluded = BTreeSet::new();
        let tokens_for = |env: &Self, snippets: &[CodeSnippet]| {
            TokenBudget::estimate(&env.render_markdown_view(snippets, &empty_excluded))
        };

        if tokens_for(self, &[]) > max_tokens {
            self.snippets.clear();
            return;
        }

        let n = self.snippets.len();
        let mut lo = 0usize;
        let mut hi = n;
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if tokens_for(self, &self.snippets[..mid]) <= max_tokens {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let keep = lo;
        if keep == n {
            return;
        }

        let boundary = &self.snippets[keep];
        let mut raw_lines: Vec<&str> = boundary.body.lines().collect();
        if boundary.truncated
            && raw_lines
                .last()
                .is_some_and(|line| line.starts_with("// ... truncated"))
        {
            raw_lines.pop();
        }

        let keep_lines = |lines: usize| {
            let mut candidate = boundary.clone();
            let mut new_body = raw_lines[..lines].join("\n");
            new_body.push_str("\n// ... truncated");
            candidate.body = new_body;
            candidate.end_line = candidate.start_line + lines - 1;
            candidate.truncated = true;
            candidate
        };
        let mut truncated_boundary: Option<CodeSnippet> = None;
        if raw_lines.len() > 2 {
            let mut trial = self.snippets[..keep].to_vec();
            let mut line_lo = 1usize;
            let mut line_hi = raw_lines.len() - 1;
            let mut best_lines: Option<usize> = None;
            while line_lo <= line_hi {
                let mid = line_lo + (line_hi - line_lo) / 2;
                trial.push(keep_lines(mid));
                let fits = tokens_for(self, &trial) <= max_tokens;
                trial.pop();

                if fits {
                    best_lines = Some(mid);
                    line_lo = mid + 1;
                } else {
                    line_hi = mid - 1;
                }
            }
            truncated_boundary = best_lines.map(keep_lines);
        }

        self.snippets.truncate(keep);
        if let Some(boundary) = truncated_boundary {
            self.snippets.push(boundary);
        }
    }

    fn budget_entities_phase(
        &mut self,
        graph: &Graph,
        root_keys: &BTreeSet<EntityKey>,
        root_decisions: &BTreeSet<EntityKey>,
        max_tokens: usize,
        allow_root_owned: bool,
    ) -> usize {
        let mut dropped: BTreeSet<EntityKey> = BTreeSet::new();
        let is_root_protected = |key: &EntityKey| -> bool {
            root_keys.contains(key)
                || root_decisions.contains(key)
                || self.direct_invariants.contains(key)
                || graph
                    .owning_component(key)
                    .is_some_and(|owner| root_keys.contains(&owner))
        };

        let distance_bands: &[u8] = if allow_root_owned {
            &[1u8]
        } else {
            &[2u8, 1u8]
        };
        let tiers: &[EntityKind] = if allow_root_owned {
            &[
                EntityKind::Flow,
                EntityKind::State,
                EntityKind::Operation,
                EntityKind::Component,
            ]
        } else {
            &[
                EntityKind::Tradeoff,
                EntityKind::Measure,
                EntityKind::Requirement,
                EntityKind::Interface,
                EntityKind::Flow,
                EntityKind::Operation,
                EntityKind::Component,
                EntityKind::State,
            ]
        };

        'outer: for &dist_band in distance_bands {
            for &target_kind in tiers {
                let removable: Vec<EntityKey> = self
                    .entities
                    .iter()
                    .rev()
                    .filter(|e| {
                        let d = self.entity_distance.get(&e.key).copied().unwrap_or(2);
                        e.key.kind == target_kind
                            && d >= dist_band
                            && !dropped.contains(&e.key)
                            && !root_keys.contains(&e.key)
                            && !self.direct_invariants.contains(&e.key)
                            && (allow_root_owned || !is_root_protected(&e.key))
                    })
                    .map(|e| e.key.clone())
                    .collect();
                if removable.is_empty() {
                    continue;
                }

                let all_tier_tokens = self.tokens_excluding(&dropped, &removable);
                if all_tier_tokens > max_tokens {
                    dropped.extend(removable);
                    continue;
                }

                let mut lo = 1usize;
                let mut hi = removable.len();
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    if self.tokens_excluding(&dropped, &removable[..mid]) <= max_tokens {
                        hi = mid;
                    } else {
                        lo = mid + 1;
                    }
                }
                dropped.extend(removable.into_iter().take(lo));
                break 'outer;
            }
        }

        let count = dropped.len();
        self.prune_dropped_entities(&dropped);
        count
    }

    fn prune_dropped_entities(&mut self, dropped: &BTreeSet<EntityKey>) {
        if dropped.is_empty() {
            return;
        }
        self.entities.retain(|e| !dropped.contains(&e.key));
        self.resolved_anchors
            .retain(|a| !dropped.contains(&a.entity));
        self.unresolved_anchors
            .retain(|a| !dropped.contains(&a.entity));
        self.config_gates.retain(|g| !dropped.contains(&g.entity));
        self.tradeoffs.retain(|t| !dropped.contains(&t.key));
        self.component_deps.retain(|k, _| !dropped.contains(k));
        self.effective_forbids.retain(|k, _| !dropped.contains(k));
        self.entity_bounds.retain(|k, _| !dropped.contains(k));
        self.measure_bounds.retain(|k, _| !dropped.contains(k));
        self.impl_bindings.retain(|k, _| !dropped.contains(k));
        self.security_bindings.retain(|k, _| !dropped.contains(k));
    }

    fn tokens_excluding(
        &self,
        already_dropped: &BTreeSet<EntityKey>,
        extra_dropped: &[EntityKey],
    ) -> usize {
        let mut excluded: BTreeSet<&EntityKey> = already_dropped.iter().collect();
        excluded.extend(extra_dropped.iter());
        TokenBudget::estimate(&self.render_markdown_view(&self.snippets, &excluded))
    }
}

impl TokenBudget {
    /// Clamp `text` to this budget, returning `(clamped_text, was_truncated)`.
    /// When `text` ends with an `_Omitted: ..._` or `_Truncated to ..._` footer line and the
    /// budget can accommodate both the truncation marker and footer, clamps the body and preserves
    /// the footer so agents still see how to expand omitted sections.
    #[must_use]
    pub fn clamp(self, text: &str) -> (String, bool) {
        let Some(max_tokens) = self.limit() else {
            return (text.to_string(), false);
        };
        if Self::estimate(text) <= max_tokens {
            return (text.to_string(), false);
        }
        let max_chars = max_tokens.saturating_mul(4);
        let marker = "\n... [TRUNCATED]\n";
        let marker_chars = marker.chars().count();

        let (body, trailing_footer) = split_trailing_footer(text);
        let footer_chars = trailing_footer.map_or(0, |f| f.chars().count());

        if let Some(footer) = trailing_footer
            && max_chars > marker_chars + footer_chars + 16
        {
            let budget_chars = max_chars - marker_chars - footer_chars;
            let cut_byte = body
                .char_indices()
                .nth(budget_chars)
                .map_or(body.len(), |(idx, _)| idx);
            let prefix = &body[..cut_byte];
            let line_cut = prefix.rfind('\n').unwrap_or(prefix.len());
            let mut out = String::with_capacity(line_cut + marker.len() + footer.len());
            out.push_str(&prefix[..line_cut]);
            out.push_str(marker);
            out.push_str(footer);
            return (out, true);
        }

        if max_chars <= marker_chars {
            let clamped: String = text.chars().take(max_chars).collect();
            return (clamped, true);
        }
        let budget_chars = max_chars - marker_chars;
        let cut_byte = text
            .char_indices()
            .nth(budget_chars)
            .map_or(text.len(), |(idx, _)| idx);
        let prefix = &text[..cut_byte];
        let line_cut = prefix.rfind('\n').unwrap_or(prefix.len());
        let mut out = String::with_capacity(line_cut + marker.len());
        out.push_str(&prefix[..line_cut]);
        out.push_str(marker);
        (out, true)
    }
}

fn split_trailing_footer(text: &str) -> (&str, Option<&str>) {
    let trimmed = text.trim_end_matches('\n');
    let Some(last_nl) = trimmed.rfind('\n') else {
        return (text, None);
    };
    let last_line = &trimmed[last_nl + 1..];
    if (last_line.starts_with("_Omitted: ") || last_line.starts_with("_Truncated to "))
        && last_line.ends_with('_')
    {
        (&text[..last_nl], Some(&text[last_nl..]))
    } else {
        (text, None)
    }
}
