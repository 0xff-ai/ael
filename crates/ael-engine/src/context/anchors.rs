//! Live code anchor resolution (reusing [`crate::bound::BoundWorkspace`] and batched Git
//! dirty-line detection) and bounded snippet extraction on [`ContextBuilder`].

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;

use ael_model::{CodeRef, Entity, VerifierRef};

use crate::bound::{AnchorLoc, ResolvedCodeAnchor, ResolvedVerifier};
use crate::context::{
    AnchorPinKind, CodeSnippet, ContextBuilder, ResolvedAnchor, SnippetOptions, UnresolvedAnchor,
};
use crate::drift::pin::find_pinned_symbol;
use crate::session::MAX_SOURCE_BYTES;

impl ContextBuilder<'_> {
    pub(crate) fn resolve_anchors(
        &self,
        entities: &[Entity],
    ) -> (Vec<ResolvedAnchor>, Vec<UnresolvedAnchor>) {
        let graph = self.bound.graph();
        let verif_idx = self.bound.index();
        let rb = self.bound.resolved_bindings();
        let mut matched_spans = Vec::new();
        let mut matched_labels = Vec::new();
        let mut unresolved = BTreeSet::new();

        for entity in entities {
            let (Some(bind), Some(entity_bindings)) = (
                graph.impl_bindings.get(&entity.key),
                rb.per_entity.get(&entity.key),
            ) else {
                continue;
            };
            let pinned_entity = self.pinfile.and_then(|pin| pin.entities.get(&entity.key));

            if entity.key.kind.is_anchorable() {
                for (raw, item) in bind.code.iter().zip(&entity_bindings.code) {
                    match (raw, item) {
                        (CodeRef::Symbol(sym), ResolvedCodeAnchor::Symbol { resolution, .. }) => {
                            match resolution {
                                AnchorLoc::Unique(loc) => {
                                    let span = self.bound.span_at(loc);
                                    let canonical = span.canonical_name();
                                    let pinned = pinned_entity
                                        .is_some_and(|le| {
                                            find_pinned_symbol(
                                                &le.signatures,
                                                canonical.as_ref(),
                                                span,
                                            )
                                            .is_some()
                                        })
                                        .then_some(AnchorPinKind::Signature);
                                    matched_spans.push((
                                        &entity.key,
                                        sym.to_string(),
                                        span,
                                        pinned,
                                        sym.purpose.clone(),
                                        self.bound.foreign_owners(&entity.key, span),
                                    ));
                                }
                                AnchorLoc::Missing | AnchorLoc::Ambiguous => {
                                    unresolved.insert(UnresolvedAnchor {
                                        entity: entity.key.clone(),
                                        anchor: sym.to_string(),
                                    });
                                }
                            }
                        }
                        (CodeRef::Label(label), ResolvedCodeAnchor::Label { matches }) => {
                            if matches.is_empty() {
                                if verif_idx.has_source() {
                                    unresolved.insert(UnresolvedAnchor {
                                        entity: entity.key.clone(),
                                        anchor: format!("@ael-label {}", label.tag),
                                    });
                                }
                            } else {
                                let pinned = pinned_entity
                                    .is_some_and(|le| le.labels.contains_key(&label.tag))
                                    .then_some(AnchorPinKind::Label);
                                for loc in matches {
                                    matched_labels.push((
                                        &entity.key,
                                        self.bound.label_at(loc),
                                        pinned,
                                        label.purpose.clone(),
                                    ));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            for (raw, verifier) in bind.verifiers.iter().zip(&entity_bindings.verifiers) {
                match (raw, verifier) {
                    (VerifierRef::Symbol(sym), ResolvedVerifier::Symbol { resolution, .. }) => {
                        match resolution {
                            AnchorLoc::Unique(loc) => {
                                let span = self.bound.span_at(loc);
                                let canonical = span.canonical_name();
                                let pinned = pinned_entity
                                    .is_some_and(|le| {
                                        find_pinned_symbol(
                                            &le.verifier_symbols,
                                            canonical.as_ref(),
                                            span,
                                        )
                                        .is_some()
                                    })
                                    .then_some(AnchorPinKind::Verifier);
                                matched_spans.push((
                                    &entity.key,
                                    sym.to_string(),
                                    span,
                                    pinned,
                                    sym.purpose.clone(),
                                    Vec::new(),
                                ));
                            }
                            AnchorLoc::Missing | AnchorLoc::Ambiguous => {
                                if verif_idx.has_source() {
                                    unresolved.insert(UnresolvedAnchor {
                                        entity: entity.key.clone(),
                                        anchor: sym.to_string(),
                                    });
                                }
                            }
                        }
                    }
                    (VerifierRef::Label(label), ResolvedVerifier::Label { matches }) => {
                        if matches.is_empty() {
                            if verif_idx.has_source() {
                                unresolved.insert(UnresolvedAnchor {
                                    entity: entity.key.clone(),
                                    anchor: format!("@ael-label {}", label.tag),
                                });
                            }
                        } else {
                            let pinned = pinned_entity
                                .is_some_and(|le| le.labels.contains_key(&label.tag))
                                .then_some(AnchorPinKind::Label);
                            for loc in matches {
                                matched_labels.push((
                                    &entity.key,
                                    self.bound.label_at(loc),
                                    pinned,
                                    label.purpose.clone(),
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let unique_files: BTreeSet<&str> = matched_spans
            .iter()
            .map(|(_, _, span, ..)| span.file.as_str())
            .chain(
                matched_labels
                    .iter()
                    .map(|(_, label_span, _, _)| label_span.file.as_str()),
            )
            .collect();
        let file_vec: Vec<&str> = unique_files.into_iter().collect();
        let dirty_by_file = self
            .bound
            .git()
            .map(|git| git.working_tree_dirty_lines(&file_vec))
            .unwrap_or_default();

        let mut resolved = BTreeSet::new();
        for (entity_key, anchor, span, pinned, purpose, foreign_owners) in matched_spans {
            let dirty = dirty_by_file
                .get(span.file.as_str())
                .is_some_and(|lines| span.intersects_lines(lines));
            resolved.insert(ResolvedAnchor {
                entity: entity_key.clone(),
                anchor,
                file: span.file.as_str().to_string(),
                start_line: span.start_line(),
                end_line: span.end_line(),
                qualified: span.canonical_name().into_owned(),
                dirty,
                pinned,
                purpose,
                foreign_owners,
            });
        }
        for (entity_key, label_span, pinned, purpose) in matched_labels {
            let dirty = dirty_by_file
                .get(label_span.file.as_str())
                .is_some_and(|lines| lines.contains(&label_span.line));
            let display = format!("@ael-label {}", label_span.tag);
            resolved.insert(ResolvedAnchor {
                entity: entity_key.clone(),
                anchor: display.clone(),
                file: label_span.file.as_str().to_string(),
                start_line: label_span.line,
                end_line: label_span.line,
                qualified: display,
                dirty,
                pinned,
                purpose,
                foreign_owners: Vec::new(),
            });
        }

        (
            resolved.into_iter().collect(),
            unresolved.into_iter().collect(),
        )
    }

    pub(crate) fn resolve_snippets_scoped(
        &self,
        anchors: &[ResolvedAnchor],
        root_keys: &BTreeSet<ael_model::EntityKey>,
        options: &SnippetOptions,
    ) -> Vec<CodeSnippet> {
        let Some(repo_root) = self.bound.repo_root() else {
            return Vec::new();
        };

        // `--snippets` covers only the direct anchors of the matched root entities.
        let mut eligible: Vec<&ResolvedAnchor> = anchors
            .iter()
            .filter(|a| root_keys.contains(&a.entity))
            .collect();
        // Prioritize code/label anchors ahead of verifier anchors for deterministic, high-signal snippets.
        eligible.sort_by_key(|a| {
            let pin_rank = match a.pinned {
                Some(AnchorPinKind::Signature) | None => 0u8,
                Some(AnchorPinKind::Label) => 1,
                Some(AnchorPinKind::Verifier) => 2,
            };
            (pin_rank, &a.file, a.start_line, &a.anchor)
        });

        let mut seen_spans = BTreeSet::new();
        // Anchors are grouped by file within each priority. Keep only the current file.
        let mut current_file = None;
        let mut source = String::new();
        let mut lines = Vec::new();
        let mut out = Vec::new();
        let mut used_bytes = 0usize;
        let max_lines = options.max_lines.max(1);

        for anchor in eligible {
            if used_bytes >= options.max_total_bytes {
                break;
            }
            let span_key = (anchor.file.clone(), anchor.start_line, anchor.end_line);
            if !seen_spans.insert(span_key) {
                continue;
            }

            if current_file != Some(&anchor.file) {
                current_file = Some(&anchor.file);
                lines = Vec::new();
                source.clear();
                let Ok(file) = fs::File::open(repo_root.join(&anchor.file)) else {
                    continue;
                };
                if !file
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_SOURCE_BYTES)
                {
                    continue;
                }
                // Bound the read even if the file grows after the metadata check.
                if file
                    .take(MAX_SOURCE_BYTES + 1)
                    .read_to_string(&mut source)
                    .is_err()
                    || source.len() as u64 > MAX_SOURCE_BYTES
                {
                    continue;
                }
                lines = source.lines().collect();
            }

            if lines.is_empty() || anchor.start_line == 0 || anchor.start_line > lines.len() {
                continue;
            }
            let start_idx = anchor.start_line - 1;
            let clamped_end_line = anchor.end_line.min(lines.len());
            if clamped_end_line < anchor.start_line {
                continue;
            }
            let available_lines = clamped_end_line - anchor.start_line + 1;
            let take_lines = available_lines.min(max_lines);
            let mut truncated = available_lines > take_lines;
            let mut end_line = anchor.start_line + take_lines - 1;
            let source_body = lines[start_idx..start_idx + take_lines].join("\n");
            let mut body = source_body.clone();
            if truncated {
                let omitted = available_lines - take_lines;
                let _ = write!(body, "\n// ... truncated ({omitted} more lines)");
            }

            let remaining = options.max_total_bytes.saturating_sub(used_bytes);
            if body.len() > remaining {
                if remaining < 64 && !out.is_empty() {
                    break;
                }
                const TRUNC_MARKER: &str = "\n// ... truncated";
                if remaining < TRUNC_MARKER.len() {
                    let cut = source_body.floor_char_boundary(remaining);
                    let kept_source = &source_body[..cut];
                    let kept_lines = kept_source.lines().count();
                    end_line = anchor.start_line + kept_lines.saturating_sub(1);
                    body = kept_source.to_string();
                } else {
                    let content_budget = remaining - TRUNC_MARKER.len();
                    let cut = source_body.floor_char_boundary(content_budget);
                    let raw_kept = &source_body[..cut];
                    let kept_source = raw_kept.strip_suffix('\n').unwrap_or(raw_kept);
                    let kept_lines = kept_source.lines().count();
                    end_line = anchor.start_line + kept_lines.saturating_sub(1);
                    body = String::with_capacity(kept_source.len() + TRUNC_MARKER.len());
                    body.push_str(kept_source);
                    body.push_str(TRUNC_MARKER);
                }
                truncated = true;
            }

            used_bytes += body.len();
            out.push(CodeSnippet {
                entity: anchor.entity.clone(),
                anchor: anchor.anchor.clone(),
                file: anchor.file.clone(),
                start_line: anchor.start_line,
                end_line,
                truncated,
                body,
            });
        }

        out
    }
}
