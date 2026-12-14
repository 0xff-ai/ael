# AEL proposals

A proposal lives in one numbered directory. Read its README for the argument, `rfc.k` for the index entry and optional `overlay.k` for the graph changes you can try. All nine initial entries are drafts.

- [0001 · A lightweight RFC process](0001-rfc-process/)
- [0002 · Documents and attachments](0002-documents-and-attachments/)
- [0003 · Overlays and projections](0003-overlays-and-projections/)
- [0004 · Typed entities and relationships](0004-typed-relationships/)
- [0005 · Canonical and authoring forms](0005-authoring-forms/)
- [0006 · Hierarchical KCL authoring](0006-hierarchical-authoring/)
- [0007 · Experimental section notation](0007-section-notation/)
- [0008 · Canonical metamodel and TypeSpec](0008-canonical-metamodel/)
- [0009 · Authoring form evaluations](0009-form-evaluations/)

## Start a proposal

Choose the next unused four-digit number. Write the full argument in `rfcs/0010-short-name/README.md`. Describe the problem, a concrete example, costs, alternatives and how someone could tell whether it works. Keep evidence and diagrams alongside it. Add a sibling `rfc.k` like this one.

```kcl
import packs.rfc
import ael.ref

rfc.Proposal("map_filter") {
    title = "Filter the system map"
    abstract = "Allow reviewers to focus on one component subtree."
    affects = [ref.component("ael_cli")]
}
```

Open a PR. The defaults are `status = "draft"` and `document = "README.md"`. The document must be a nonempty file within the proposal. Use `depends_on = ["0005"]` for a prerequisite or `supersedes = ["0005"]` for a replacement. Reviewers record the outcome as accepted, rejected or superseded. Git retains prior versions.

## Try a projection

Run from the repository root with a CLI built from this branch. The embedded compiler supplies the [RFC pack](../schema/projection/packs/rfc/proposal.k) and [edit types](../schema/projection/overlay/main.k) only during projection. No setup in the live spec is needed.

```sh
ael diff --with 0006
ael map --with 0006,0007
ael check --with 0001,0002,0003,0004,0005,0006,0007,0008,0009
```

Each command accepts `--json`. A selection expands prerequisites once. Compare the [forms overlay](0005-authoring-forms/overlay.k) with its [hierarchical client](0006-hierarchical-authoring/overlay.k). The projected map shows a common canonical component. Its presence says nothing about whether code exists.

Use `check --with` for graph consistency and ordinary `check` for implementation and lock checks. Selecting a proposal never accepts it. Only the current working spec provides a baseline. No command applies the edits to disk. Revisit overlays when the baseline changes. See [composition rules](0003-overlays-and-projections/) for conflicts and limits.
