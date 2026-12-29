//! Pure-Rust `gix` + `similar` Git provenance walker across entity renames for `ael history`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::normalize_repo_path;
use ael_model::{Entity, EntityKind};
use gix::bstr::ByteSlice as _;
use gix::object::tree::diff::ChangeDetached;
use similar::TextDiff;

use crate::git::{GitRepo, join_repo_prefix, lookup_subtree};
use crate::history::{HistoryGitProvenance, ProvenanceCommit, ProvenanceEvent};

/// Cap on total commits walked so huge repositories without recent `.ael/` edits remain bounded.
const MAX_WALK_COMMITS: usize = 20_000;

/// Calls that name the owner of an operation or a state in its reference: the current constructor,
/// and the one of revisions written before references were spelled like declarations.
const OWNER_CONSTRUCTORS: [&str; 2] = ["Component(", "component("];

struct CandidateCommit {
    timestamp: Option<i64>,
    commit: ProvenanceCommit,
}

/// Sort candidates newest first by Git numeric author Unix timestamp (descending), with undated
/// commits strictly last, then hash for determinism.
fn sort_candidates(candidates: &mut [CandidateCommit]) {
    candidates.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.commit.hash.cmp(&b.commit.hash))
    });
}

/// Evidence from the changed KCL files on one side of a commit. Historical specs
/// may use older schemas, so tracing never compiles them against today's ontology.
#[derive(Default)]
struct Snapshot {
    declarations: BTreeMap<String, Declaration>,
    bindings: BTreeMap<String, BTreeSet<String>>,
}

struct Declaration {
    file: String,
    line: usize,
    statement: String,
    /// Component named by the `owner` field of an operation or state.
    owner: Option<String>,
    block: String,
}

impl Declaration {
    fn continues(&self, previous: &Self) -> bool {
        if self.statement.is_empty() {
            return false;
        }
        if self.statement == previous.statement {
            return true;
        }
        // Require both proximity and substantial shared text for edited statements.
        if self.file != previous.file || self.line.abs_diff(previous.line) > 3 {
            return false;
        }
        let current: BTreeSet<_> = self.statement.split_whitespace().collect();
        let old: BTreeSet<_> = previous.statement.split_whitespace().collect();
        let shared = current.intersection(&old).count();
        shared >= 5 && shared * 5 >= current.len().max(old.len()) * 4
    }
}

impl Snapshot {
    fn index(&mut self, file: &str, text: &str, kind: EntityKind, subtype: Option<&str>) {
        let lines: Vec<_> = text.lines().collect();
        for (i, header) in lines.iter().enumerate() {
            let Some(body_start) = header.find('{') else {
                continue;
            };
            let Some((schema, args)) = header[..body_start]
                .trim_end()
                .strip_suffix(')')
                .and_then(|call| call.split_once('('))
            else {
                continue;
            };
            // Older revisions bind an entity in a block of its own: `impl.Bind(<ref>) {...}`.
            let binding = schema == "impl.Bind";
            let class = schema.rsplit('.').next().unwrap();
            if !binding
                && EntityKind::from_schema_name(schema) != Some(kind)
                && !subtype.is_some_and(|s| class.eq_ignore_ascii_case(s))
            {
                continue;
            }
            let mut block = header.to_string();
            if !header.trim_end().ends_with('}') {
                for line in &lines[i + 1..] {
                    block.push(' ');
                    block.push_str(line.trim());
                    if line.starts_with('}') {
                        break;
                    }
                }
            }
            let body = &block[body_start + 1..];
            if binding {
                if let Some(name) = binding_target(args, kind) {
                    self.index_binding(&name, body);
                }
            } else if let Some(name) = declaration_id(args) {
                if let Some(binds) = field_value(body, "binds") {
                    self.index_binding(&name, binds);
                }
                let statement = field_value(body, "statement")
                    .and_then(quoted)
                    .unwrap_or_default()
                    .to_owned();
                let owner = field_value(body, "owner")
                    .and_then(|value| quoted(value.split_once('(')?.1.trim()))
                    .map(str::to_owned);
                self.declarations.insert(
                    name,
                    Declaration {
                        file: file.to_owned(),
                        line: i,
                        statement,
                        owner,
                        block,
                    },
                );
            }
        }
    }

    fn index_binding(&mut self, name: &str, body: &str) {
        for field in ["code", "verifiers", "gaps"] {
            let Some((list, _)) = field_value(body, field)
                .and_then(|value| value.strip_prefix('['))
                .and_then(|value| value.split_once(']'))
            else {
                continue;
            };
            let list = list.trim();
            if !list.is_empty() {
                self.bindings
                    .entry(name.to_owned())
                    .or_default()
                    .insert(format!("{field}:{list}"));
            }
        }
    }

    /// The declaration that `name` replaces in this commit, or `None` if none or several match.
    ///
    /// Operations and states once had the ID `<owner>::<name>`, so a removed declaration with that
    /// ID is the predecessor. Any other rename must be unique among both removed and added
    /// declarations.
    fn predecessor<'a>(
        &'a self,
        after: &Self,
        name: &str,
        current: &Declaration,
    ) -> Option<(&'a String, &'a Declaration)> {
        if let Some(owner) = &current.owner {
            let qualified = format!("{owner}::{name}");
            if !after.declarations.contains_key(&qualified)
                && let Some(prev) = self.declarations.get_key_value(&qualified)
            {
                return Some(prev);
            }
        }
        let matches = |old: &str, prev: &Declaration, new: &str, decl: &Declaration| {
            decl.continues(prev)
                || self
                    .bindings
                    .get(old)
                    .zip(after.bindings.get(new))
                    .is_some_and(|(a, b)| !a.is_disjoint(b))
        };
        let mut removed = self.declarations.iter().filter(|(old, prev)| {
            !after.declarations.contains_key(*old) && matches(old, prev, name, current)
        });
        let (old, prev) = removed.next()?;
        if removed.next().is_some()
            || after.declarations.iter().any(|(new, decl)| {
                new != name && !self.declarations.contains_key(new) && matches(old, prev, new, decl)
            })
        {
            return None;
        }
        Some((old, prev))
    }
}

pub(crate) struct EntityProvenanceTracer<'a> {
    git: GitRepo<'a>,
    kind: EntityKind,
    subtype: Option<String>,
    name: String,
}

impl<'a> EntityProvenanceTracer<'a> {
    pub(crate) fn new(repo_root: &'a Path, entity: &Entity) -> Self {
        Self {
            git: GitRepo::new(repo_root),
            kind: entity.key.kind,
            subtype: entity.subtype.as_ref().map(|name| name.replace('_', "")),
            name: entity.key.id.to_string(),
        }
    }

    pub(crate) fn collect(mut self, max_commits: usize) -> HistoryGitProvenance {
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
        for info_res in walk.take(MAX_WALK_COMMITS) {
            let Ok(info) = info_res else {
                continue;
            };
            let Ok(commit) = info.object() else {
                continue;
            };

            let commit_ael = commit_ael_tree(&commit, &ael_repo_path);
            // Diff against the first parent, skipping trees inherited from any parent.
            let mut parents = commit
                .parent_ids()
                .filter_map(|id| id.object().ok()?.try_into_commit().ok())
                .map(|parent| commit_ael_tree(&parent, &ael_repo_path));
            let parent_ael = parents.next().flatten();
            let same_tree = |tree: &Option<gix::Tree<'_>>| {
                tree.as_ref().map(|t| t.id) == commit_ael.as_ref().map(|t| t.id)
            };
            if same_tree(&parent_ael) {
                continue;
            }
            let other_parent_aels: Vec<_> = parents.collect();
            if other_parent_aels.iter().any(same_tree) {
                continue;
            }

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
                            Some(time.seconds),
                            time.format_or_unix(gix::date::time::format::ISO8601_STRICT),
                            author_name,
                        ),
                        Err(_) => (None, String::new(), author_name),
                    }
                }
                Err(_) => (None, String::new(), String::new()),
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

        sort_candidates(&mut candidates);

        let history = candidates
            .into_iter()
            .take(max_commits)
            .map(|c| c.commit)
            .collect();

        HistoryGitProvenance::History(history)
    }

    fn analyze_ael_changes(
        &mut self,
        repo: &gix::Repository,
        changes: &[ChangeDetached],
        other_parent_aels: &[Option<gix::Tree<'_>>],
    ) -> Option<(ProvenanceEvent, Vec<String>, Vec<String>)> {
        let mut before = Snapshot::default();
        let mut after = Snapshot::default();
        let mut files = BTreeSet::new();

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
                }
                | ChangeDetached::Rewrite {
                    location,
                    source_entry_mode: previous_entry_mode,
                    source_id: previous_id,
                    entry_mode,
                    id,
                    ..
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
            };

            // Per-file TREESAME on merge commits: skip paths whose (entry_mode, id) in M matches
            // any other parent's `.ael/` tree entry at the same path.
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

            let rel_inside_ael = normalize_repo_path(&location.to_str_lossy()).into_owned();
            if !rel_inside_ael.ends_with(".k") || rel_inside_ael.starts_with(".gen/") {
                continue;
            }

            let read_blob = |id: Option<gix::ObjectId>| {
                id.and_then(|id| repo.find_object(id).ok())
                    .map(|o| o.detach().data)
                    .unwrap_or_default()
            };
            let old_bytes = read_blob(old_id);
            let new_bytes = read_blob(new_id);
            let old_text = String::from_utf8_lossy(&old_bytes);
            let new_text = String::from_utf8_lossy(&new_bytes);
            let file = format!(".ael/{rel_inside_ael}");
            before.index(&file, &old_text, self.kind, self.subtype.as_deref());
            after.index(&file, &new_text, self.kind, self.subtype.as_deref());
            let diff = TextDiff::from_lines(old_text.as_ref(), new_text.as_ref());
            if diff.iter_all_changes().any(|change| {
                change.tag() != similar::ChangeTag::Equal && self.line_mentions_name(change.value())
            }) {
                files.insert(file);
            }
        }

        let mut names = vec![self.name.clone()];
        let event = match (
            before.declarations.get(&self.name),
            after.declarations.get(&self.name),
        ) {
            (None, Some(current))
                if let Some((old, prev)) = before.predecessor(&after, &self.name, current) =>
            {
                files.insert(prev.file.clone());
                files.insert(current.file.clone());
                names.push(old.clone());
                self.name.clone_from(old);
                ProvenanceEvent::Renamed
            }
            (None, Some(_)) => ProvenanceEvent::Introduced,
            (Some(a), Some(b)) if a.block != b.block || a.file != b.file => {
                files.insert(b.file.clone());
                ProvenanceEvent::Amended
            }
            (Some(_), None) => ProvenanceEvent::Amended,
            _ if files.is_empty() => return None,
            _ => ProvenanceEvent::Referenced,
        };
        Some((event, names, files.into_iter().collect()))
    }

    fn line_mentions_name(&self, line: &str) -> bool {
        let name = &self.name;
        let ref_pat = format!("{}.{name}", self.kind.as_str());
        for literal in [format!("\"{name}\""), format!("'{name}'")] {
            let mut literals = line.match_indices(&literal);
            // Entities of different kinds can share an ID.
            if literals.any(|(idx, _)| callee_kind(&line[..idx]).is_none_or(|k| k == self.kind)) {
                return true;
            }
        }
        if let Some((comp, leaf)) = name.split_once("::") {
            let scoped_ref = format!("\"{comp}\").{}(\"{leaf}\")", self.kind.as_str());
            let scoped_decl = format!("\"{comp}\"), \"{leaf}\"");
            if OWNER_CONSTRUCTORS.iter().any(|call| {
                line.split(call)
                    .skip(1)
                    .any(|rest| rest.starts_with(&scoped_ref) || rest.starts_with(&scoped_decl))
            }) {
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

fn field_value<'a>(body: &'a str, field: &str) -> Option<&'a str> {
    body.match_indices(field).find_map(|(idx, _)| {
        let tail = &body[idx + field.len()..];
        Some(tail.trim_start().strip_prefix('=')?.trim_start())
    })
}

/// Kind of the reference or declaration whose argument list opens at the end of `text`, such as
/// `ref.Component(` or `ael.Operation(`.
fn callee_kind(text: &str) -> Option<EntityKind> {
    let callee = text.trim_end().strip_suffix('(')?;
    let name = callee
        .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()?;
    EntityKind::from_schema_name(name).or_else(|| name.parse().ok())
}

fn quoted(value: &str) -> Option<&str> {
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    value[1..].split_once(quote).map(|(body, _)| body)
}

/// Id of a declaration, from its arguments. An operation or state that takes its component as the
/// first argument has the ID `<component>::<name>`.
fn declaration_id(args: &str) -> Option<String> {
    if let Some((owner, leaf)) = args.rsplit_once(',') {
        let comp = quoted(owner.split_once('(')?.1.trim())?;
        return Some(format!("{comp}::{}", quoted(leaf.trim())?));
    }
    quoted(args.trim()).map(str::to_owned)
}

/// ID that a reference in the arguments of a binding names, when it has the kind `kind`.
/// Accepts the lowercase constructors of older revisions, such as `component`.
fn binding_target(args: &str, kind: EntityKind) -> Option<String> {
    let (prefix, leaf) = args.rsplit_once('(')?;
    let constructor = prefix.rsplit('.').next()?;
    if EntityKind::from_schema_name(constructor) != Some(kind) && constructor != kind.as_str() {
        return None;
    }
    let leaf = quoted(leaf.trim())?;
    if let Some((_, owner)) = OWNER_CONSTRUCTORS
        .iter()
        .find_map(|call| prefix.split_once(call))
    {
        return Some(format!("{}::{leaf}", quoted(owner.trim())?));
    }
    Some(leaf.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(hash: &str, timestamp: Option<i64>, date: &str) -> CandidateCommit {
        CandidateCommit {
            timestamp,
            commit: ProvenanceCommit {
                hash: hash.to_owned(),
                short_hash: hash[..7.min(hash.len())].to_owned(),
                date: date.to_owned(),
                author: "alice".to_owned(),
                subject: "msg".to_owned(),
                body: String::new(),
                event: ProvenanceEvent::Amended,
                matched_names: Vec::new(),
                files: Vec::new(),
            },
        }
    }

    #[test]
    fn provenance_sorts_undated_commits_strictly_last_even_after_pre_1970() {
        let mut candidates = vec![
            candidate("aaaaaaa", None, ""),
            candidate("bbbbbbb", Some(-86_400), "1969-12-31T00:00:00+00:00"),
            candidate("ccccccc", Some(0), "1970-01-01T00:00:00+00:00"),
            candidate("ddddddd", Some(100), "1970-01-01T00:01:40+00:00"),
            candidate("eeeeeee", None, ""),
        ];
        sort_candidates(&mut candidates);
        let hashes: Vec<_> = candidates.iter().map(|c| c.commit.hash.as_str()).collect();
        assert_eq!(
            hashes,
            vec!["ddddddd", "ccccccc", "bbbbbbb", "aaaaaaa", "eeeeeee"]
        );
    }

    #[test]
    fn provenance_sorts_cross_timezone_iso_dates_by_numeric_instant() {
        let parse = |iso: &str| {
            let time = gix::date::parse(iso, None).expect("valid ISO8601 date");
            (
                Some(time.seconds),
                time.format_or_unix(gix::date::time::format::ISO8601_STRICT),
            )
        };
        let (t1, d1) = parse("2026-12-01T10:00:00+09:00"); // 01:00Z
        let (t2, d2) = parse("2026-12-01T03:00:00+00:00"); // 03:00Z
        let (t3, d3) = parse("2026-11-30T22:00:00-05:00"); // 03:00Z (tie with t2, hash breaks tie)
        let mut candidates = vec![
            candidate("1111111", t1, &d1),
            candidate("3333333", t3, &d3),
            candidate("2222222", t2, &d2),
        ];
        sort_candidates(&mut candidates);
        let hashes: Vec<_> = candidates.iter().map(|c| c.commit.hash.as_str()).collect();
        assert_eq!(hashes, vec!["2222222", "3333333", "1111111"]);
    }
}
