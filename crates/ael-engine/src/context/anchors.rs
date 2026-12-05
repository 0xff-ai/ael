//! Live code anchor resolution (reusing [`crate::bound::BoundWorkspace`] and batched Git
//! dirty-line detection) and bounded snippet extraction on [`ContextBuilder`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;

use ael_model::{Entity, VerifierRef};

use crate::bound::AnchorResolution;
use crate::context::{
    AnchorLockKind, CodeSnippet, ContextBuilder, ResolvedAnchor, SnippetOptions, UnresolvedAnchor,
};

impl ContextBuilder<'_> {
    pub(crate) fn resolve_anchors(
        &self,
        entities: &[Entity],
    ) -> (Vec<ResolvedAnchor>, Vec<UnresolvedAnchor>) {
        let graph = self.bound.graph();
        let verif_idx = self.bound.index();
        let mut matched_spans = Vec::new();
        let mut matched_labels = Vec::new();
        let mut unresolved = BTreeSet::new();

        for entity in entities {
            let locked_entity = self
                .lockfile
                .and_then(|lock| lock.entities.get(&entity.key));

            if entity.key.kind.is_anchorable() {
                for sym in graph.symbol_refs(&entity.key) {
                    let (resolution, _) = self.bound.resolve_symbol_for(&entity.key, sym);
                    match resolution {
                        AnchorResolution::Unique(span) => {
                            let canonical = span.canonical_name();
                            let locked = locked_entity
                                .is_some_and(|le| le.signatures.contains_key(canonical.as_ref()))
                                .then_some(AnchorLockKind::Signature);
                            matched_spans.push((
                                &entity.key,
                                sym.to_string(),
                                span,
                                locked,
                                sym.purpose.clone(),
                            ));
                        }
                        AnchorResolution::Missing | AnchorResolution::Ambiguous => {
                            unresolved.insert(UnresolvedAnchor {
                                entity: entity.key.clone(),
                                anchor: sym.to_string(),
                            });
                        }
                    }
                }
            }

            for verifier in graph.verifier_refs(&entity.key) {
                if let VerifierRef::Symbol(sym) = verifier {
                    let (resolution, _) = AnchorResolution::resolve_verification(verif_idx, sym);
                    match resolution {
                        AnchorResolution::Unique(span) => {
                            let canonical = span.canonical_name();
                            let locked = locked_entity
                                .is_some_and(|le| {
                                    le.verifier_symbols.contains_key(canonical.as_ref())
                                })
                                .then_some(AnchorLockKind::Verifier);
                            matched_spans.push((
                                &entity.key,
                                sym.to_string(),
                                span,
                                locked,
                                sym.purpose.clone(),
                            ));
                        }
                        AnchorResolution::Missing | AnchorResolution::Ambiguous => {
                            if verif_idx.has_source() {
                                unresolved.insert(UnresolvedAnchor {
                                    entity: entity.key.clone(),
                                    anchor: sym.to_string(),
                                });
                            }
                        }
                    }
                }
            }

            let labels = graph.label_refs(&entity.key);
            if !labels.is_empty() {
                let scoped_files = self.bound.verifier_scoped_files(&entity.key);
                for label in labels {
                    let matches = verif_idx.resolve_label(&scoped_files, label.as_str());
                    if matches.is_empty() {
                        if verif_idx.has_source() {
                            unresolved.insert(UnresolvedAnchor {
                                entity: entity.key.clone(),
                                anchor: format!("@ael-label {}", label.tag),
                            });
                        }
                    } else {
                        let locked = locked_entity
                            .is_some_and(|le| le.labels.contains_key(&label.tag))
                            .then_some(AnchorLockKind::Label);
                        for label_span in matches {
                            matched_labels.push((
                                &entity.key,
                                label_span,
                                locked,
                                label.purpose.clone(),
                            ));
                        }
                    }
                }
            }
        }

        let unique_files: BTreeSet<&str> = matched_spans
            .iter()
            .map(|(_, _, span, _, _)| span.file.as_str())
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
        for (entity_key, anchor, span, locked, purpose) in matched_spans {
            let dirty = dirty_by_file
                .get(span.file.as_str())
                .is_some_and(|lines| span.span.intersects(lines));
            resolved.insert(ResolvedAnchor {
                entity: entity_key.clone(),
                anchor,
                file: span.file.as_str().to_string(),
                start_line: span.start_line(),
                end_line: span.end_line(),
                qualified: span.canonical_name().into_owned(),
                dirty,
                locked,
                purpose,
            });
        }
        for (entity_key, label_span, locked, purpose) in matched_labels {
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
                locked,
                purpose,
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
            let lock_rank = match a.locked {
                Some(AnchorLockKind::Signature) | None => 0u8,
                Some(AnchorLockKind::Label) => 1,
                Some(AnchorLockKind::Verifier) => 2,
            };
            (lock_rank, &a.file, a.start_line, &a.anchor)
        });

        let mut seen_spans = BTreeSet::new();
        let mut file_cache: BTreeMap<String, Vec<String>> = BTreeMap::new();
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

            let lines = match file_cache.entry(anchor.file.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let Ok(text) = fs::read_to_string(repo_root.join(&anchor.file)) else {
                        continue;
                    };
                    entry.insert(text.lines().map(str::to_string).collect())
                }
            };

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
