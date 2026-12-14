"""Built-in Work Pack — Milestones and work items (`Milestone`, `Item`) bound to AEL entities.

Enable with `[ael] packs = ["work"]` in `.ael/kcl.mod` and `import packs.work as work`
to track bugs, features, chores, and research items with typed `ael.Ref` links into the system graph.

`work.Item` keeps `kind`, `priority`, and `status` as open strings so repos can either use the
default vocabularies (`WorkItemKind`, `WorkPriority`, `WorkStatus`) directly or narrow/replace
them in `.ael/ext/work.k` via `schema WorkItem[slug: str](work.Item):`.
"""
import ael

# Default priority tier vocabulary for `work.Item` (`p0` highest through `p3`).
type WorkPriority = "p0" | "p1" | "p2" | "p3"

# Default lifecycle state vocabulary for `work.Item`.
type WorkStatus = "proposed" | "ready" | "in_progress" | "blocked" | "deferred" | "done"

# Default item classification vocabulary for `work.Item`.
type WorkItemKind = "bug" | "feature" | "chore" | "research"

schema MilestoneRef:
    """Typed reference to a `work.Milestone` (`work.milestone("slug")`)."""
    id: str # Canonical `snake_case` milestone slug.

    check:
        len(id) > 0, "work.MilestoneRef id must be non-empty"

schema ItemRef:
    """Typed reference to a `work.Item` (`work.item("slug")`)."""
    id: str # Canonical `snake_case` item slug.

    check:
        len(id) > 0, "work.ItemRef id must be non-empty"

# Build a typed `MilestoneRef` for `work.Milestone("<slug>")`.
milestone = lambda slug: str -> MilestoneRef { MilestoneRef { id = slug } }

# Build a typed `ItemRef` for `work.Item("<slug>")`.
item = lambda slug: str -> ItemRef { ItemRef { id = slug } }

schema Milestone[slug: str]:
    """Named grouping for a release, horizon, or themed track of work items.

    Examples
    --------
    ```kcl
    work.Milestone("p0_trust") {
        title = "Trust, enforcement, and CI correctness"
        statement = "Close silent contract bypasses across diff, check, and agent diagnostics."
        target_window = "horizon_1"
    }
    ```
    """
    id: str = slug # Stable canonical `snake_case` milestone identifier.
    title: str # Display name of two to eight words in sentence case.
    statement: str # One sentence stating the concrete goal of this milestone.
    description?: str # Optional scope notes or exit criteria beyond `statement`.
    target_window?: str # Optional horizon or release window label (e.g. `"horizon_1"`, `"post_eval_a"`).

    check:
        len(id) > 0, "work.Milestone id must be non-empty"
        len(title) > 0, "work.Milestone title must be non-empty"
        len(statement) > 0, "work.Milestone statement must be non-empty"

schema Item[slug: str]:
    """Tracked backlog item linked to AEL entities and validated by `work/*` rules.

    Subclass in `.ael/ext/work.k` to narrow `kind`, `priority`, or `status` to a repo-specific
    vocabulary or add custom fields; `work.Item.instances(True)` collects all subclasses.

    Examples
    --------
    ```kcl
    work.Item("fix_diff_broken_anchors") {
        title = "Fix diff broken-anchor attribution"
        statement = "Make ael diff --fail-on-breaking report renamed anchored symbols and impacted invariants."
        kind = "bug"
        priority = "p0"
        status = "ready"
        milestone = work.milestone("p0_trust")
        targets = [ref.component("ael_model"), ref.component("ael_cli")]
    }
    ```
    """
    id: str = slug # Stable canonical `snake_case` item identifier.
    title: str # Display name in sentence case.
    statement: str # One concrete sentence stating the desired outcome.
    kind: str # Item class (default vocabulary: `WorkItemKind`; narrow or replace in `.ael/ext/`).
    priority: str # Priority tier (default vocabulary: `WorkPriority`; narrow or replace in `.ael/ext/`).
    status: str = "proposed" # Current lifecycle state (default vocabulary: `WorkStatus`; narrow or replace in `.ael/ext/`).
    milestone?: MilestoneRef # Optional `work.Milestone` grouping (`work.milestone("<slug>")`).
    targets?: [ael.Ref] # Core AEL entities this item fixes, hardens, or extends.
    motivated_by?: [ael.Ref] # `Requirement`, `Invariant`, `Decision`, or `Assumption` refs driving this item.
    depends_on?: [ItemRef] # Other `work.Item`s that must land before this item.
    observed?: str # Concrete evidence, failure mode, or repro motivating the item.
    plan?: str # Proposed implementation approach or notes.
    acceptance?: [str] # Concrete exit criteria verifying the item is done.
    revisit_when?: str # Explicit gate for `deferred` or `research` items (required when `status == "deferred"`).
    blocked_reason?: str # Why the item is blocked (required when `status == "blocked"`).
    links?: [str] # External spec paths, issue URLs, or PR links.

    check:
        len(id) > 0, "work.Item id must be non-empty"
        len(title) > 0, "work.Item title must be non-empty"
        len(statement) > 0, "work.Item statement must be non-empty"
        len(kind) > 0, "work.Item kind must be non-empty"
        len(priority) > 0, "work.Item priority must be non-empty"
        len(status) > 0, "work.Item status must be non-empty"
        (blocked_reason and len(blocked_reason) > 0) if status == "blocked", "blocked work.Item must set blocked_reason"
        (revisit_when and len(revisit_when) > 0) if status == "deferred", "deferred work.Item must set revisit_when"
