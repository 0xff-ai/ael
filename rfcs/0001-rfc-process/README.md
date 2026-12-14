# RFC-0001 · A lightweight RFC process

## Why keep proposals beside the code?

A contributor exploring a new authoring form needs to know what was considered, what the proposed change would affect and which decisions bind the compiler today. A chat transcript hides the argument from the next contributor. Putting a tentative decision in the live graph would expose it as a governing contract. This proposal keeps those lifetimes separate.

## A proposal in review

Follow the [two-file convention](../). This directory is itself an example. A number identifies a discussion across directory renames. A short descriptive slug identifies its KCL declaration. Keep both stable. A reader can review the whole proposal on a phone without evaluating KCL. An agent can read the abstract and affected components before loading the full argument.

Use a pull request for discussion. Record the outcome and the reason in the document. Acceptance authorizes a direction. A change to the actual system still needs its own review. For example, we could accept canonical normalization, defer a section syntax and reject a requirement for lossless comment round trips. Split independently decidable work into separate proposals. Keep the scope of any accepted subset explicit in the outcome.

When a choice takes effect, add or revise the governing Decision and link back to the proposal in its rationale. A temporary Change can coordinate migration. Remove the Change when migration ends. A replacement proposal names its predecessor in supersedes. Mark the predecessor superseded when the replacement is accepted.

## Scope of automation

Check selected proposals on demand. A missing document or cyclic prerequisite should fail that selection. An unrelated draft becoming stale must leave normal builds alone. A reviewer can check every compatible proposal together or run competing alternatives separately. An RFC has no authority to waive a rule.

A managed state machine would require synchronizing review and delivery with yet another record. Four dispositions plus Git history are sufficient until an actual review fails for lack of information. Revisit the convention after several proposals have been accepted, rejected or split. Look for an answer to a practical question. Could someone outside the original conversation explain the choice and find what enforces it?
