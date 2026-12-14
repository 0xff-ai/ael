# RFC-0003 · Overlays and projections

## The question

What would the architecture look like if we chose hierarchical authoring and section notation together? A reviewer should be able to inspect the shared components, compare the proposed graph with today's graph and find dangling references before editing a source file.

A projection takes a snapshot of the working specification and an explicit set of overlays. It builds a candidate graph in memory. A proposal can carry an overlay, but the edit types have no knowledge of proposal status. The [example here](overlay.k) models a possible home for graph transformations in the domain model. The initial prototype evaluates edits in the KCL frontend.

## Edits

A proposal may add a complete typed entity, change selected fields or remove a live entity. For example, in a repository with an unreferenced legacy component, a migration could look like this.

```kcl
import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("reader") {
        title = "Reader"
        statement = "Reads canonical documents and returns the normalized graph to the CLI."
    }
}
overlay.Patch(ref.component("cli")) {
    uses = [ref.component("reader")]
}
overlay.Remove(ref.component("legacy"))
```

A patch replaces each named field in full. An empty list clears a collection. Include existing entries you want to keep. The [schema](../../schema/projection/overlay/main.k) restricts patching to prose and a small set of typed relationships. Identity is immutable. Individual edge edits need stable identifiers for parallel edges first.

## Composition

1. Resolve four-digit numbers, expand prerequisites once and reject cycles. A selection containing a replacement and its predecessor fails. Apply prerequisites before dependants.
2. Reject duplicate additions, missing targets, writes to the same field and removal of an edited entity. Disjoint fields can coexist. A dependent proposal may patch an entity introduced by a prerequisite.
3. Rebuild references and derived indexes. Removing an entity drops its own bindings. References from surviving entities remain visible as errors. Compare the candidate and baseline using AEL's semantic diff.
4. Inspect the map and diff even if a candidate is incomplete. Run the projected check for static rules and active change references. No implementation evidence or new waiver is implied.

Try `ael diff --with 0006,0007`. Both proposals require 0004 and 0005. The canonical component appears exactly once. If both overwrite the compiler's statement, the failure should name both writers and the field.

## Limits

A clean graph can still embody contradictory premises. Reviewers must check those in prose. A source patch was another option. It would make composition sensitive to formatting and file moves. Semantic edits instead need maintenance as entities change. When an addition lands, remove the corresponding edit from the remaining projection and preserve the original in Git. Review partial adoption explicitly. No percentage inferred from a graph proves code works.
