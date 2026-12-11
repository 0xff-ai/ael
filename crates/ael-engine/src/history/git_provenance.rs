//! Pure-Rust `gix` + `similar` Git provenance walker across entity aliases for `ael history`.

use std::collections::BTreeSet;
use std::path::Path;

use ael_ast::normalize_repo_path;
use ael_model::Entity;
use gix::bstr::ByteSlice as _;
use gix::object::tree::diff::ChangeDetached;
use similar::{DiffOp, TextDiff};

use crate::git::{GitRepo, join_repo_prefix, lookup_subtree};
use crate::history::{HistoryGitProvenance, ProvenanceCommit, ProvenanceEvent};

/// Cap on total commits walked so huge repositories without recent `.ael/` edits remain bounded.
const MAX_WALK_COMMITS: usize = 20_000;

struct CandidateCommit {
    timestamp: i64,
    commit: ProvenanceCommit,
}

#[derive(Default)]
struct CommitMatchState {
    added_decl_names: BTreeSet<String>,
    removed_decl_names: BTreeSet<String>,
    matched_names: BTreeSet<String>,
    added_alias_line: bool,
    touched_own_block: bool,
    files: BTreeSet<String>,
}

/// Stateful Git provenance walker for one [`Entity`] across its canonical ID and aliases.
pub(crate) struct EntityProvenanceTracer<'a> {
    git: GitRepo<'a>,
    ns: &'static str,
    canonical_id: &'a str,
    aliases: BTreeSet<&'a str>,
    tracked_names: Vec<String>,
}

impl<'a> EntityProvenanceTracer<'a> {
    pub(crate) fn new(repo_root: &'a Path, entity: &'a Entity) -> Self {
        let mut tracked_names: Vec<String> = Vec::new();
        tracked_names.push(entity.key.id.as_str().to_string());
        for alias in &entity.aliases {
            let s = alias.as_str();
            if !tracked_names.iter().any(|n| n == s) {
                tracked_names.push(s.to_string());
            }
        }
        Self {
            git: GitRepo::new(repo_root),
            ns: entity.key.kind.as_str(),
            canonical_id: entity.key.id.as_str(),
            aliases: entity.aliases.iter().map(|a| a.as_str()).collect(),
            tracked_names,
        }
    }

    pub(crate) fn collect(&self, max_commits: usize) -> HistoryGitProvenance {
        if max_commits == 0 {
            return HistoryGitProvenance::Disabled;
        }

        let Some(repo) = self
            .git
            .open_repo()
            .ok()
            .filter(|repo| repo.workdir().is_some())
        else {
            return HistoryGitProvenance::Unavailable(
                "Repository is not a Git working tree; showing live AEL provenance only."
                    .to_string(),
            );
        };

        let Ok(head_commit) = repo.head_commit() else {
            return HistoryGitProvenance::Unavailable(
                "Repository has no commits yet; showing live AEL provenance only.".to_string(),
            );
        };

        let prefix = self.git.repo_prefix(&repo);
        let ael_repo_path = join_repo_prefix(prefix.as_deref(), ".ael");
        let empty_tree = repo.empty_tree();
        let diff_opts = gix::diff::Options::default().with_rewrites(None);

        let Ok(walk) = repo
            .rev_walk([head_commit.id])
            .sorting(gix::revision::walk::Sorting::ByCommitTime(
                gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
            ))
            .all()
        else {
            return HistoryGitProvenance::History(Vec::new());
        };

        let mut candidates: Vec<CandidateCommit> = Vec::new();
        for (walked, info_res) in walk.enumerate() {
            if walked >= MAX_WALK_COMMITS {
                break;
            }
            let Ok(info) = info_res else {
                continue;
            };
            let Ok(commit) = info.object() else {
                continue;
            };

            let commit_ael = commit_ael_tree(&commit, &ael_repo_path);
            let parents: Vec<gix::Commit<'_>> = commit
                .parent_ids()
                .filter_map(|id| id.object().ok()?.try_into_commit().ok())
                .collect();

            let (parent_ael, other_parent_aels): (
                Option<gix::Tree<'_>>,
                Vec<Option<gix::Tree<'_>>>,
            ) = match parents.as_slice() {
                [] => {
                    if commit_ael.is_none() {
                        continue;
                    }
                    (None, Vec::new())
                }
                [single] => {
                    let p_ael = commit_ael_tree(single, &ael_repo_path);
                    if commit_ael.as_ref().map(|t| t.id) == p_ael.as_ref().map(|t| t.id) {
                        continue;
                    }
                    (p_ael, Vec::new())
                }
                many => {
                    let commit_ael_id = commit_ael.as_ref().map(|t| t.id);
                    let mut parent_trees = Vec::with_capacity(many.len());
                    let mut treesame_with_any_parent = false;
                    for parent in many {
                        let p_ael = commit_ael_tree(parent, &ael_repo_path);
                        if p_ael.as_ref().map(|t| t.id) == commit_ael_id {
                            treesame_with_any_parent = true;
                            break;
                        }
                        parent_trees.push(p_ael);
                    }
                    if treesame_with_any_parent {
                        continue;
                    }
                    let mut iter = parent_trees.into_iter();
                    let first = iter.next().flatten();
                    (first, iter.collect())
                }
            };

            let Ok(changes) = repo.diff_tree_to_tree(
                Some(parent_ael.as_ref().unwrap_or(&empty_tree)),
                Some(commit_ael.as_ref().unwrap_or(&empty_tree)),
                Some(diff_opts),
            ) else {
                continue;
            };

            let Some((event, matched_names, files)) =
                self.analyze_ael_changes(&repo, &changes, &other_parent_aels)
            else {
                continue;
            };

            let hash = commit.id.to_hex().to_string();
            let short_hash = commit
                .short_id()
                .map(|p| p.to_string())
                .unwrap_or_else(|_| hash[..7.min(hash.len())].to_string());

            let (timestamp, date, author) = match commit.author() {
                Ok(sig) => {
                    let author_name = sig.name.to_str_lossy().into_owned();
                    match sig.time() {
                        Ok(time) => (
                            time.seconds,
                            time.format_or_unix(gix::date::time::format::ISO8601_STRICT),
                            author_name,
                        ),
                        Err(_) => (0, String::new(), author_name),
                    }
                }
                Err(_) => (0, String::new(), String::new()),
            };

            let (subject, body) = match commit.message() {
                Ok(msg) => (
                    msg.title.to_str_lossy().trim().to_string(),
                    msg.body
                        .map(|b| b.to_str_lossy().trim().to_string())
                        .unwrap_or_default(),
                ),
                Err(_) => (String::new(), String::new()),
            };

            candidates.push(CandidateCommit {
                timestamp,
                commit: ProvenanceCommit {
                    hash,
                    short_hash,
                    date,
                    author,
                    subject,
                    body,
                    event,
                    matched_names,
                    files,
                },
            });
        }

        // Sort newest first by Git numeric author Unix timestamp (descending), then hash for determinism.
        candidates.sort_by(|a, b| {
            b.timestamp
                .cmp(&a.timestamp)
                .then_with(|| a.commit.hash.cmp(&b.commit.hash))
        });

        let history = candidates
            .into_iter()
            .take(max_commits)
            .map(|c| c.commit)
            .collect();

        HistoryGitProvenance::History(history)
    }

    fn analyze_ael_changes(
        &self,
        repo: &gix::Repository,
        changes: &[ChangeDetached],
        other_parent_aels: &[Option<gix::Tree<'_>>],
    ) -> Option<(ProvenanceEvent, Vec<String>, Vec<String>)> {
        let mut state = CommitMatchState::default();

        for change in changes {
            let (location, old_id, new_id, merge_entry_state) = match change {
                ChangeDetached::Addition {
                    location,
                    entry_mode,
                    id,
                    ..
                } => {
                    if !entry_mode.is_blob() {
                        continue;
                    }
                    (
                        location.as_bstr(),
                        None,
                        Some(*id),
                        Some((*entry_mode, *id)),
                    )
                }
                ChangeDetached::Deletion {
                    location,
                    entry_mode,
                    id,
                    ..
                } => {
                    if !entry_mode.is_blob() {
                        continue;
                    }
                    (location.as_bstr(), Some(*id), None, None)
                }
                ChangeDetached::Modification {
                    location,
                    previous_entry_mode,
                    previous_id,
                    entry_mode,
                    id,
                } => {
                    if !previous_entry_mode.is_blob() && !entry_mode.is_blob() {
                        continue;
                    }
                    (
                        location.as_bstr(),
                        previous_entry_mode.is_blob().then_some(*previous_id),
                        entry_mode.is_blob().then_some(*id),
                        Some((*entry_mode, *id)),
                    )
                }
                ChangeDetached::Rewrite {
                    location,
                    source_entry_mode,
                    source_id,
                    entry_mode,
                    id,
                    ..
                } => {
                    if !source_entry_mode.is_blob() && !entry_mode.is_blob() {
                        continue;
                    }
                    (
                        location.as_bstr(),
                        source_entry_mode.is_blob().then_some(*source_id),
                        entry_mode.is_blob().then_some(*id),
                        Some((*entry_mode, *id)),
                    )
                }
            };

            // Per-file TREESAME on merge commits: skip paths whose (entry_mode, id) in M matches
            // any other parent's `.ael/` tree entry at the same path.
            if !other_parent_aels.is_empty() {
                let treesame_with_other_parent = other_parent_aels.iter().any(|parent_tree| {
                    let parent_state = parent_tree
                        .as_ref()
                        .and_then(|t| {
                            t.lookup_entry(location.split(|&b| b == b'/'))
                                .ok()
                                .flatten()
                        })
                        .map(|e| (e.mode(), e.id().detach()));
                    parent_state == merge_entry_state
                });
                if treesame_with_other_parent {
                    continue;
                }
            }

            let rel_inside_ael = normalize_repo_path(&location.to_str_lossy()).into_owned();
            if rel_inside_ael == ".gen" || rel_inside_ael.starts_with(".gen/") {
                continue;
            }

            let old_bytes = old_id
                .and_then(|id| repo.find_object(id).ok())
                .map(|o| o.detach().data)
                .unwrap_or_default();
            let new_bytes = new_id
                .and_then(|id| repo.find_object(id).ok())
                .map(|o| o.detach().data)
                .unwrap_or_default();

            let old_text = String::from_utf8_lossy(&old_bytes);
            let new_text = String::from_utf8_lossy(&new_bytes);
            let diff = TextDiff::from_lines(old_text.as_ref(), new_text.as_ref());
            let old_lines: Vec<&str> = diff
                .old_slices()
                .iter()
                .map(|s| s.trim_end_matches(['\r', '\n']))
                .collect();
            let new_lines: Vec<&str> = diff
                .new_slices()
                .iter()
                .map(|s| s.trim_end_matches(['\r', '\n']))
                .collect();
            let file_exists_after = new_id.is_some();
            let mut file_matched = false;

            for op in diff.ops() {
                if matches!(op, DiffOp::Equal { .. }) {
                    continue;
                }
                // `Delete` has an empty new range and `Insert` an empty old range.
                for &body in old_lines.get(op.old_range()).unwrap_or_default() {
                    if self.inspect_diff_line(body, false, &mut state) {
                        file_matched = true;
                    }
                }
                for &body in new_lines.get(op.new_range()).unwrap_or_default() {
                    if self.inspect_diff_line(body, true, &mut state) {
                        file_matched = true;
                    }
                }
                if !file_exists_after {
                    continue;
                }
                // A deletion is attributed to the declaration enclosing the line before it.
                let probes = match *op {
                    DiffOp::Delete { new_index: 0, .. } => 0..0,
                    DiffOp::Delete { new_index, .. } => new_index..new_index + 1,
                    _ => op.new_range().start + 1..op.new_range().end + 1,
                };
                for line_num in probes {
                    if let Some(owner_slug) = enclosing_decl_slug_in_lines(&new_lines, line_num)
                        && self.tracked_names.contains(&owner_slug)
                    {
                        state.touched_own_block = true;
                        file_matched = true;
                        state.matched_names.insert(owner_slug);
                    }
                }
            }

            if file_matched {
                state.files.insert(format!(".ael/{rel_inside_ael}"));
            }
        }

        if !state.touched_own_block && state.matched_names.is_empty() {
            return None;
        }

        let event = self.classify_event(&state);
        Some((
            event,
            state.matched_names.into_iter().collect(),
            state.files.into_iter().collect(),
        ))
    }

    fn inspect_diff_line(&self, body: &str, is_add: bool, state: &mut CommitMatchState) -> bool {
        let mut matched = false;
        for name in &self.tracked_names {
            if self.line_mentions_name(body, name) {
                matched = true;
                state.matched_names.insert(name.clone());
                if is_decl_line(body, name) {
                    if is_add {
                        state.added_decl_names.insert(name.clone());
                    } else {
                        state.removed_decl_names.insert(name.clone());
                    }
                }
                if is_add && body.contains("aliases") && self.aliases.contains(name.as_str()) {
                    state.added_alias_line = true;
                }
            }
        }
        matched
    }

    fn classify_event(&self, state: &CommitMatchState) -> ProvenanceEvent {
        if (!state.removed_decl_names.is_empty()
            && !state.added_decl_names.is_empty()
            && state.removed_decl_names != state.added_decl_names)
            || (state.added_alias_line && state.added_decl_names.contains(self.canonical_id))
        {
            ProvenanceEvent::Renamed
        } else if !state.added_decl_names.is_empty() && state.removed_decl_names.is_empty() {
            ProvenanceEvent::Introduced
        } else if state.touched_own_block || !state.removed_decl_names.is_empty() {
            ProvenanceEvent::Amended
        } else {
            ProvenanceEvent::Referenced
        }
    }

    fn line_mentions_name(&self, line: &str, name: &str) -> bool {
        let double_q = format!("\"{name}\"");
        let single_q = format!("'{name}'");
        let ref_pat = format!("{}.{name}", self.ns);
        if line.contains(&double_q) || line.contains(&single_q) {
            return true;
        }
        if let Some((comp, leaf)) = name.split_once("::") {
            let scoped_ref = format!("component(\"{comp}\").{}(\"{leaf}\")", self.ns);
            let scoped_decl = format!("component(\"{comp}\"), \"{leaf}\"");
            if line.contains(&scoped_ref) || line.contains(&scoped_decl) {
                return true;
            }
        }
        if let Some(idx) = line.find(&ref_pat) {
            let after = idx + ref_pat.len();
            let next_ok = line[after..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
            let prev_ok = line[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
            if prev_ok && next_ok {
                return true;
            }
        }
        false
    }
}

fn commit_ael_tree<'r>(commit: &gix::Commit<'r>, ael_repo_path: &str) -> Option<gix::Tree<'r>> {
    let root_tree = commit.tree().ok()?;
    lookup_subtree(&root_tree, ael_repo_path).ok().flatten()
}

fn is_decl_line(line: &str, name: &str) -> bool {
    let trimmed = line.trim();
    let call_dq = format!("(\"{name}\")");
    let call_sq = format!("('{name}')");
    let id_dq = format!("id = \"{name}\"");
    let id_sq = format!("id = '{name}'");
    if let Some((comp, leaf)) = name.split_once("::") {
        let scoped_dq = format!("component(\"{comp}\"), \"{leaf}\")");
        if trimmed.contains(&scoped_dq) {
            return true;
        }
    }
    trimmed.contains(&call_dq)
        || trimmed.contains(&call_sq)
        || trimmed.starts_with(&id_dq)
        || trimmed.starts_with(&id_sq)
}

fn enclosing_decl_slug_in_lines(lines: &[&str], line_num: usize) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    let idx = line_num.saturating_sub(1).min(lines.len() - 1);
    for i in (0..=idx).rev() {
        let l = lines[i];
        if !l.starts_with(' ') && !l.starts_with('\t') && !l.trim().is_empty() {
            if let Some(slug) = extract_slug_from_header(l) {
                return Some(slug);
            }
            if l.trim() == "}" && i < idx {
                return None;
            }
        }
    }
    None
}

fn extract_slug_from_header(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.contains('{') {
        return None;
    }
    let open = trimmed.find('(')?;
    let brace = trimmed.find('{')?;
    let close = trimmed[..brace].rfind(')')?;
    if close <= open {
        return None;
    }
    let inner = trimmed[open + 1..close].trim();
    if let Some((first, second)) = inner.rsplit_once(',') {
        let leaf = second.trim();
        let leaf_str = leaf
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| leaf.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
        if let Some(c_open) = first.find('(')
            && let Some(c_close) = first[c_open + 1..].find(')')
        {
            let comp_inner = first[c_open + 1..c_open + 1 + c_close].trim();
            let comp_str = comp_inner
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    comp_inner
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })?;
            return Some(format!("{comp_str}::{leaf_str}"));
        }
    }
    if (inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2)
        || (inner.starts_with('\'') && inner.ends_with('\'') && inner.len() >= 2)
    {
        return Some(inner[1..inner.len() - 1].to_string());
    }
    None
}
