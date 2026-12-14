# RFC-0002 · Documents and attachments

## The full argument belongs on disk

An abstract that helps a reviewer choose what to read cannot carry an entire design. The Redis example alone needs room for working code, failed sketches, diffs and evaluation results. Preserve these in ordinary files that render in a repository browser. Keep a single authoritative argument even when several graph entities refer to it.

## Start with a single link

The RFC pack resolves the primary document relative to the proposal directory. It defaults to README.md. A proposal may use a different local file. A missing file, an empty argument or a path escaping the proposal directory fails selection. A Markdown link from that document is sufficient for supporting material today.

A future shared attachment should have an owner, a relative file path and an optional purpose. Resolve the file from its declaring file. Store a repository-relative identity for reverse lookup. Two decisions can refer to the same diagram without copying it. A reverse lookup should show both decisions and the reasons each cites it.

For example, the authoring evaluation could attach a task description, a baseline Redis graph and a results file. A reviewer following the results should find the exact experiment. A reproducibility-sensitive report can cite a Git revision. A changing draft diagram needs no new lock entry on each edit.

## Boundaries and rollout

A document does not establish that a symbol exists or that a test passed. Preserve implementation bindings for those obligations. Avoid checking generated Markdown heading slugs until a stable convention is justified. Embedding the text in KCL would duplicate escaping and cost native rendering. A central document registry would burden one-off links.

Before generalizing, exercise a move, a shared attachment and a missing target. Diagnostics should identify the declaring file and the failed path. Require a second use outside RFCs before adding a generic core type. The current pack implements only the primary document.
