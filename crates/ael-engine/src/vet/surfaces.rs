//! Advisory public-surface review for `ael vet --section surfaces`.
//!
//! Surfaces are seeded only by directly operation-bound callable declarations. They are ranked
//! into four explainable tiers, grouped by component and receiver/file, and never affect
//! `ael check` exit status. Paste-ready recipes are computed lazily for rendered candidates only.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use ael_ast::model::LanguageId;
use ael_ast::paths::dir_of;
use ael_ast::{IgnoreFilter, Role, SymbolIndex, SymbolKind, SymbolSpan};
use ael_model::{CodeRef, EntityKey, EntityKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{PagedSection, SectionPages};
use crate::anchor_recipe::{
    AnchorBindingKind, code_recipe_for_span_with_file_fallback, symbol_bound_by_map,
};
use crate::bound::{AnchorResolution, BoundWorkspace};

/// Explainable priority tier for an unbound public surface candidate.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum SurfaceTier {
    #[serde(rename = "api_family")]
    Tier1ApiFamily,
    #[serde(rename = "modeled_receiver")]
    Tier2ModeledReceiver,
    #[serde(rename = "anchored_file_receiver")]
    Tier3AnchoredFileReceiver,
    #[serde(rename = "anchored_file_free")]
    Tier4AnchoredFileFree,
}

impl SurfaceTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tier1ApiFamily => "api_family",
            Self::Tier2ModeledReceiver => "modeled_receiver",
            Self::Tier3AnchoredFileReceiver => "anchored_file_receiver",
            Self::Tier4AnchoredFileFree => "anchored_file_free",
        }
    }
}

impl fmt::Display for SurfaceTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One unbound public callable suggested for operation modeling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SurfaceCandidateRow {
    pub file: String,
    pub qualified: String,
    pub name: String,
    pub kind: String,
    pub line_start: usize,
    pub visibility: String,
    pub tier: SurfaceTier,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchored_by: Vec<EntityKey>,
}

/// A group of surface candidates sharing `(component, receiver_or_file)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SurfaceGroupRow {
    pub component: String,
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub best_tier: SurfaceTier,
    pub best_tier_count: usize,
    pub candidate_count: usize,
    #[serde(default)]
    pub unbindable_count: usize,
    pub candidates: Vec<SurfaceCandidateRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct ReceiverIdentity {
    language: String,
    scope: String,
    receiver: String,
}

struct Seed<'a> {
    span: &'a SymbolSpan,
    entity: EntityKey,
    receiver_identity: Option<ReceiverIdentity>,
    tokens: Vec<String>,
}

pub(crate) struct SurfaceCandidate<'a> {
    span: &'a SymbolSpan,
    receiver: Option<String>,
    tier: SurfaceTier,
    reason: String,
    anchored_by: Vec<EntityKey>,
    file_recipe_name: String,
}

struct SurfaceGroup<'a> {
    component: String,
    group: String,
    receiver: Option<String>,
    file: Option<String>,
    best_tier_count: usize,
    unbindable_count: usize,
    candidates: Vec<SurfaceCandidate<'a>>,
}

impl SurfaceGroup<'_> {
    fn family_count(&self) -> usize {
        if self.candidates[0].tier == SurfaceTier::Tier1ApiFamily {
            self.best_tier_count
        } else {
            0
        }
    }
}

struct FileAnchorIndex<'a> {
    direct: HashMap<String, Vec<&'a SymbolSpan>>,
    aliases: HashMap<String, Vec<&'a SymbolSpan>>,
}

impl<'a> FileAnchorIndex<'a> {
    fn build(spans: &'a [SymbolSpan]) -> Self {
        let mut direct: HashMap<String, Vec<&'a SymbolSpan>> = HashMap::new();
        let mut aliases: HashMap<String, Vec<&'a SymbolSpan>> = HashMap::new();
        for span in spans {
            if span.is_import() {
                continue;
            }
            for suffix in span.anchor_suffixes() {
                direct.entry(suffix).or_default().push(span);
            }
            if span.accepts_dot_anchor_separator() {
                for suffix in span.anchor_suffixes() {
                    if suffix.contains("::") {
                        direct
                            .entry(suffix.replace("::", "."))
                            .or_default()
                            .push(span);
                    }
                }
            }
            for pkg_name in span.package_names() {
                let mut rest = pkg_name.as_str();
                while rest.len() >= span.qualified.len() {
                    if rest != span.qualified {
                        aliases.entry(rest.to_owned()).or_default().push(span);
                        if span.accepts_dot_anchor_separator() && rest.contains("::") {
                            aliases
                                .entry(rest.replace("::", "."))
                                .or_default()
                                .push(span);
                        }
                    }
                    let Some((_, tail)) = rest.split_once("::") else {
                        break;
                    };
                    rest = tail;
                }
            }
        }
        Self { direct, aliases }
    }

    fn unique_file_recipe_name(&self, target: &SymbolSpan) -> Option<String> {
        for name in [target.name.as_str(), target.qualified.as_str()] {
            let matches = self
                .direct
                .get(name)
                .filter(|v| !v.is_empty())
                .or_else(|| self.aliases.get(name).filter(|v| !v.is_empty()));
            let Some(matches) = matches else {
                continue;
            };
            let resolved = match matches.as_slice() {
                [] => None,
                [single] => Some(*single),
                many => {
                    let defs: Vec<&SymbolSpan> =
                        many.iter().copied().filter(|s| s.is_definition()).collect();
                    match defs.as_slice() {
                        [single_def] => Some(*single_def),
                        _ => SymbolSpan::collapse_build_variant(&defs),
                    }
                }
            };
            if let Some(found) = resolved
                && found.file == target.file
                && found.bytes == target.bytes
                && found.qualified == target.qualified
            {
                return Some(name.to_owned());
            }
        }
        None
    }
}

pub(crate) struct SurfaceCollection<'a> {
    groups: Vec<SurfaceGroup<'a>>,
    unbindable_count: usize,
    candidate_count: usize,
}

fn is_excluded_file(index: &SymbolIndex, custom_ignore: &IgnoreFilter, file: &str) -> bool {
    custom_ignore.is_ignored(file)
        || index.is_generated(file)
        || index.is_test_file(file)
        || matches!(index.role(file), Some(Role::Test | Role::Irrelevant))
}

fn is_eligible_span(span: &SymbolSpan) -> bool {
    span.as_decl().is_some()
        && span.kind().is_callable()
        && span.is_public()
        && span.is_production()
        && !span.is_test()
        && !span.is_test_entry()
}

fn receiver_name(span: &SymbolSpan) -> Option<String> {
    if span.kind() != SymbolKind::Method {
        return None;
    }
    let (receiver, _) = span.qualified.rsplit_once("::")?;
    (!receiver.is_empty()).then(|| receiver.to_owned())
}

fn receiver_identity(span: &SymbolSpan, receiver: &str) -> ReceiverIdentity {
    let language = span.language().map_or("", |id| id.as_str()).to_owned();
    let scope = match language.as_str() {
        "rust" | "go" | "csharp" => dir_of(span.file.as_str()).to_owned(),
        _ => span.file.as_str().to_owned(),
    };
    ReceiverIdentity {
        language,
        scope,
        receiver: receiver.to_owned(),
    }
}

fn component_for_span(
    bound: &BoundWorkspace<'_>,
    span: &SymbolSpan,
    focus: &BTreeSet<String>,
) -> Option<String> {
    let owners = bound.symbol_owners(span);
    if !focus.is_empty() {
        let mut matched: Vec<&str> = owners
            .iter()
            .map(|key| key.id.as_str())
            .filter(|id| focus.contains(*id))
            .collect();
        matched.sort_unstable();
        matched.dedup();
        return (!matched.is_empty()).then(|| matched.join(", "));
    }
    if owners.is_empty() {
        return Some("unowned".to_owned());
    }
    let mut ids: Vec<&str> = owners.iter().map(|key| key.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    Some(ids.join(", "))
}

fn tokenize_identifier(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for segment in name.split(|c: char| !c.is_alphanumeric()) {
        if segment.is_empty() {
            continue;
        }
        let chars: Vec<char> = segment.chars().collect();
        let mut current = String::new();
        for (idx, &ch) in chars.iter().enumerate() {
            if !current.is_empty() && ch.is_uppercase() {
                let prev = chars[idx - 1];
                let next_lower = chars.get(idx + 1).is_some_and(|c| c.is_lowercase());
                if prev.is_lowercase()
                    || prev.is_ascii_digit()
                    || (prev.is_uppercase() && next_lower)
                {
                    tokens.push(std::mem::take(&mut current).to_ascii_lowercase());
                }
            }
            current.push(ch);
        }
        if !current.is_empty() {
            tokens.push(current.to_ascii_lowercase());
        }
    }
    tokens
}

fn is_token_prefix(short: &[String], long: &[String]) -> bool {
    short.len() <= long.len() && long[..short.len()] == *short
}

fn is_subsequence(short: &[String], long: &[String]) -> bool {
    let mut idx = 0usize;
    for token in long {
        if idx < short.len() && short[idx] == *token {
            idx += 1;
        }
    }
    idx == short.len()
}

fn family_match(candidate: &[String], bound: &[String]) -> bool {
    if candidate.is_empty() || bound.is_empty() {
        return false;
    }
    if is_token_prefix(candidate, bound) || is_token_prefix(bound, candidate) {
        return true;
    }
    let common = candidate
        .iter()
        .zip(bound)
        .take_while(|(a, b)| a == b)
        .count();
    if common < 2 {
        return false;
    }
    let (short, long) = if candidate.len() <= bound.len() {
        (candidate, bound)
    } else {
        (bound, candidate)
    };
    is_subsequence(short, long)
}

fn is_c_family(span: &SymbolSpan) -> bool {
    span.language()
        .is_some_and(|id| matches!(id.as_str(), "c" | "cuda"))
}

fn choose_definition<'a>(spans: &[&'a SymbolSpan]) -> &'a SymbolSpan {
    let mut chosen = spans[0];
    for &cand in &spans[1..] {
        let better = match (cand.is_definition(), chosen.is_definition()) {
            (true, false) => true,
            (false, true) => false,
            _ => (cand.start_line(), cand.bytes.start) < (chosen.start_line(), chosen.bytes.start),
        };
        if better {
            chosen = cand;
        }
    }
    chosen
}

/// Collect ranked, grouped public-surface candidates seeded by operation-bound callables.
pub(crate) fn collect_surfaces<'a>(
    bound: &BoundWorkspace<'a>,
    custom_ignore: &IgnoreFilter,
    focus: &BTreeSet<String>,
) -> SurfaceCollection<'a> {
    let index = bound.index();
    let graph = bound.graph();

    let bound_map = symbol_bound_by_map(Some(bound), None);
    let mut bound_code_keys: BTreeSet<(String, usize, usize)> = BTreeSet::new();
    let mut bound_callable_identities: BTreeSet<(String, String)> = BTreeSet::new();
    for ((file, start, end), entries) in &bound_map {
        if entries
            .iter()
            .any(|entry| entry.kind == AnchorBindingKind::Code)
        {
            bound_code_keys.insert((file.clone(), *start, *end));
            if let Some(span) = index
                .file(file)
                .iter()
                .find(|span| span.bytes.start == *start && span.bytes.end == *end)
                && span.kind().is_callable()
            {
                bound_callable_identities.insert((file.clone(), span.qualified.clone()));
            }
        }
    }

    let mut seeds: Vec<Seed<'a>> = Vec::new();
    let mut seen_seeds: BTreeSet<(EntityKey, String, usize, usize)> = BTreeSet::new();
    for (entity, binding) in &graph.impl_bindings {
        if entity.kind != EntityKind::Operation {
            continue;
        }
        let owned = bound.owned_files_for_entity(entity);
        for code in &binding.code {
            let CodeRef::Symbol(sym) = code else {
                continue;
            };
            let (resolution, _) = AnchorResolution::resolve_scoped_ref(index, owned, sym);
            let AnchorResolution::Unique(span) = resolution else {
                continue;
            };
            if !span.kind().is_callable()
                || !span.is_production()
                || span.is_test()
                || is_excluded_file(index, custom_ignore, span.file.as_str())
            {
                continue;
            }
            let key = (
                entity.clone(),
                span.file.to_string(),
                span.bytes.start,
                span.bytes.end,
            );
            if !seen_seeds.insert(key) {
                continue;
            }
            let receiver = receiver_name(span);
            let receiver_identity = receiver
                .as_deref()
                .map(|receiver| receiver_identity(span, receiver));
            seeds.push(Seed {
                span,
                entity: entity.clone(),
                receiver_identity,
                tokens: tokenize_identifier(&span.name),
            });
        }
    }

    let mut anchored_files: BTreeSet<String> = BTreeSet::new();
    let mut seeds_by_file: BTreeMap<String, Vec<&Seed<'a>>> = BTreeMap::new();
    let mut seeds_by_receiver: BTreeMap<ReceiverIdentity, Vec<&Seed<'a>>> = BTreeMap::new();
    for seed in &seeds {
        let file = seed.span.file.to_string();
        anchored_files.insert(file.clone());
        seeds_by_file.entry(file).or_default().push(seed);
        if let Some(identity) = &seed.receiver_identity {
            seeds_by_receiver
                .entry(identity.clone())
                .or_default()
                .push(seed);
        }
    }

    let mut by_file_qualified: BTreeMap<(String, String), Vec<&'a SymbolSpan>> = BTreeMap::new();
    let mut c_defined_in_scope: BTreeSet<(LanguageId, String)> = BTreeSet::new();
    for file in index.parsed_files() {
        if is_excluded_file(index, custom_ignore, file) {
            continue;
        }
        let file_is_anchored = anchored_files.contains(file);
        for span in index.file(file) {
            if !is_eligible_span(span) {
                continue;
            }
            if is_c_family(span)
                && span.is_definition()
                && let Some(lang) = span.language()
                && component_for_span(bound, span, focus).is_some()
                && (file_is_anchored
                    || bound_code_keys.contains(&(
                        file.to_owned(),
                        span.bytes.start,
                        span.bytes.end,
                    ))
                    || bound_callable_identities
                        .contains(&(file.to_owned(), span.qualified.clone())))
            {
                c_defined_in_scope.insert((lang, span.name.clone()));
            }
            by_file_qualified
                .entry((file.to_owned(), span.qualified.clone()))
                .or_default()
                .push(span);
        }
    }

    let mut groups: BTreeMap<(String, String), SurfaceGroup<'a>> = BTreeMap::new();
    let mut file_anchor_cache: HashMap<&'a str, FileAnchorIndex<'a>> = HashMap::new();
    let mut unbindable_count = 0usize;
    let mut candidate_count = 0usize;

    for ((file, _qualified), spans) in by_file_qualified {
        let span = choose_definition(&spans);
        if is_c_family(span)
            && !span.is_definition()
            && span
                .language()
                .is_some_and(|lang| c_defined_in_scope.contains(&(lang, span.name.clone())))
        {
            continue;
        }
        let key = (file.clone(), span.bytes.start, span.bytes.end);
        if bound_code_keys.contains(&key)
            || bound_callable_identities.contains(&(file.clone(), span.qualified.clone()))
        {
            continue;
        }

        let Some(component) = component_for_span(bound, span, focus) else {
            continue;
        };
        let receiver = receiver_name(span);
        let receiver_id = receiver
            .as_deref()
            .map(|receiver| receiver_identity(span, receiver));
        let tokens = tokenize_identifier(&span.name);

        let mut family_seed: Option<&Seed<'a>> = None;
        if let Some(file_seeds) = seeds_by_file.get(&file) {
            family_seed = file_seeds
                .iter()
                .copied()
                .find(|seed| family_match(&tokens, &seed.tokens));
        }
        if family_seed.is_none()
            && let Some(identity) = &receiver_id
            && let Some(receiver_seeds) = seeds_by_receiver.get(identity)
        {
            family_seed = receiver_seeds
                .iter()
                .copied()
                .find(|seed| family_match(&tokens, &seed.tokens));
        }

        let (tier, reason, anchored_by) = if let Some(seed) = family_seed {
            (
                SurfaceTier::Tier1ApiFamily,
                format!(
                    "same identifier family as operation-bound `{}` (`{}`)",
                    seed.span.qualified, seed.entity
                ),
                vec![seed.entity.clone()],
            )
        } else if let Some(identity) = &receiver_id {
            if let Some(receiver_seeds) = seeds_by_receiver.get(identity) {
                let seed = receiver_seeds[0];
                (
                    SurfaceTier::Tier2ModeledReceiver,
                    format!(
                        "method on modeled receiver `{}` beside operation-bound `{}`",
                        receiver.as_deref().unwrap_or_default(),
                        seed.span.qualified
                    ),
                    vec![seed.entity.clone()],
                )
            } else if anchored_files.contains(&file) {
                (
                    SurfaceTier::Tier3AnchoredFileReceiver,
                    "method on another receiver in a production file with an anchored operation"
                        .to_owned(),
                    Vec::new(),
                )
            } else {
                continue;
            }
        } else if anchored_files.contains(&file) {
            (
                SurfaceTier::Tier4AnchoredFileFree,
                "free function in a production file with an anchored operation".to_owned(),
                Vec::new(),
            )
        } else {
            continue;
        };

        let group_key = (
            component.clone(),
            receiver.clone().unwrap_or_else(|| file.clone()),
        );
        let group = groups.entry(group_key).or_insert_with(|| SurfaceGroup {
            component,
            group: receiver.clone().unwrap_or_else(|| file.clone()),
            receiver: receiver.clone(),
            file: if receiver.is_some() {
                None
            } else {
                Some(file.clone())
            },
            best_tier_count: 0,
            unbindable_count: 0,
            candidates: Vec::new(),
        });

        let file_index = file_anchor_cache
            .entry(span.file.as_str())
            .or_insert_with(|| FileAnchorIndex::build(index.file(span.file.as_str())));
        let Some(file_recipe_name) = file_index.unique_file_recipe_name(span) else {
            unbindable_count += 1;
            group.unbindable_count += 1;
            continue;
        };

        candidate_count += 1;
        group.candidates.push(SurfaceCandidate {
            span,
            receiver: receiver.clone(),
            tier,
            reason,
            anchored_by,
            file_recipe_name,
        });
    }

    let mut groups: Vec<SurfaceGroup<'a>> = groups
        .into_values()
        .filter(|group| !group.candidates.is_empty())
        .collect();
    for group in &mut groups {
        group.candidates.sort_by(|a, b| {
            (
                a.tier,
                a.span.file.as_str(),
                a.span.start_line(),
                a.span.qualified.as_str(),
            )
                .cmp(&(
                    b.tier,
                    b.span.file.as_str(),
                    b.span.start_line(),
                    b.span.qualified.as_str(),
                ))
        });
        let best = group.candidates[0].tier;
        group.best_tier_count = group.candidates.partition_point(|c| c.tier == best);
    }
    groups.sort_by(|a, b| {
        let rank = |g: &SurfaceGroup<'_>| (g.candidates[0].tier, Reverse(g.best_tier_count));
        rank(a)
            .cmp(&rank(b))
            .then_with(|| (&a.component, &a.group).cmp(&(&b.component, &b.group)))
    });

    SurfaceCollection {
        groups,
        unbindable_count,
        candidate_count,
    }
}

/// Reserve every API family before allocating lower tiers, one candidate per group
/// per pass. Candidates in each group are already in tier order.
fn preview_counts(groups: &[SurfaceGroup<'_>], limit: usize) -> Vec<usize> {
    use SurfaceTier::*;
    let mut counts: Vec<_> = groups.iter().map(SurfaceGroup::family_count).collect();
    let mut remaining = limit.saturating_sub(counts.iter().sum());
    for pass in 0..3 {
        for tier in [
            Tier2ModeledReceiver,
            Tier3AnchoredFileReceiver,
            Tier4AnchoredFileFree,
        ] {
            for (group, count) in groups.iter().zip(&mut counts) {
                if remaining == 0 {
                    return counts;
                }
                if *count == group.family_count() + pass
                    && group.candidates.get(*count).is_some_and(|c| c.tier == tier)
                {
                    *count += 1;
                    remaining -= 1;
                }
            }
        }
    }
    counts
}

pub(super) fn build_surfaces_page<'a>(
    index: &'a SymbolIndex,
    collection: SurfaceCollection<'a>,
    pages: &SectionPages,
    compact: bool,
) -> (PagedSection<SurfaceGroupRow>, usize, usize) {
    let total = collection.groups.len();
    let dedicated = pages.selected == Some("surfaces");
    let start = if dedicated {
        pages.offset.min(total)
    } else {
        0
    };
    let limit = pages.limit;
    let preview = compact && dedicated && limit != 0;
    // A compact preview starts at the requested group. JSON and full Markdown
    // retain repository-wide totals for ordinary group pagination.
    let candidate_count = if compact && start > 0 {
        collection.groups[start..]
            .iter()
            .map(|g| g.candidates.len())
            .sum()
    } else {
        collection.candidate_count
    };
    let counts = if preview {
        preview_counts(&collection.groups[start..], limit)
    } else {
        let max_groups = if limit == 0 { total } else { limit };
        collection
            .groups
            .iter()
            .skip(start)
            .take(max_groups)
            .map(|g| {
                if compact && !dedicated {
                    g.family_count().min(1)
                } else {
                    g.candidates.len()
                }
            })
            .collect()
    };
    let shown = counts.iter().sum::<usize>();
    let mut items = Vec::new();
    for (group, take) in collection.groups.into_iter().skip(start).zip(counts) {
        if take == 0 {
            continue;
        }
        let best_tier = group.candidates[0].tier;
        let candidate_count = group.candidates.len();
        let candidates = group
            .candidates
            .into_iter()
            .take(take)
            .map(|candidate| {
                let span = candidate.span;
                let visibility = if span.is_public() {
                    "pub"
                } else if span.is_restricted() {
                    "internal"
                } else {
                    "private"
                }
                .to_owned();
                SurfaceCandidateRow {
                    file: span.file.to_string(),
                    qualified: span.qualified.clone(),
                    name: span.name.clone(),
                    kind: span.kind().as_str().to_owned(),
                    line_start: span.start_line(),
                    visibility,
                    tier: candidate.tier,
                    receiver: candidate.receiver,
                    reason: candidate.reason,
                    recipe: (!compact || candidate.tier == SurfaceTier::Tier1ApiFamily).then(
                        || {
                            code_recipe_for_span_with_file_fallback(
                                index,
                                span,
                                &candidate.file_recipe_name,
                            )
                        },
                    ),
                    anchored_by: candidate.anchored_by,
                }
            })
            .collect();
        items.push(SurfaceGroupRow {
            component: group.component,
            group: group.group,
            receiver: group.receiver,
            file: group.file,
            best_tier,
            best_tier_count: group.best_tier_count,
            candidate_count,
            unbindable_count: group.unbindable_count,
            candidates,
        });
    }

    let next_offset = start + items.len();
    let extra_flags = &pages.extra_flags;
    let next_command = if preview {
        (shown < candidate_count).then(|| {
            let mut command = String::from("ael vet --section surfaces --limit 0");
            if start > 0 {
                command.push_str(&format!(" --offset {start}"));
            }
            command.push_str(extra_flags);
            command
        })
    } else {
        (next_offset < total).then(|| {
            format!(
                "ael vet --section surfaces --offset {next_offset} --limit {limit}{extra_flags}"
            )
        })
    };
    let page = PagedSection {
        total,
        offset: start,
        limit,
        items,
        next_command,
    };
    (page, collection.unbindable_count, candidate_count)
}
