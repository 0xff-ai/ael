# Overview

AEL describes a system in four facets. **Intent** says what the system is for and what it must uphold. **Architecture** identifies the parts and their boundaries. **Behavior** describes how they interact and fail. **Reasoning** explains why the design took this shape.

The spec lives in `.ael/` as typed KCL. Its entities bind to source files, symbols and tests. `ael check` checks the spec and its bindings deterministically with zero LLM calls. It never runs tests or proves the claims in prose.

## Follow a claim into the code

Suppose an offline importer needs to post entries without linking an HTTP server. Record that outcome as a `Requirement`. A `Decision` explains why the ledger handles validation and which alternatives the team rejected. The ledger component forbids a dependency on the server. Its posting operation describes what happens when validation fails.

`impl.Bind` connects these claims to the repository.

- `owns` assigns files to components. If a ledger file imports the server, AEL can identify both owners and report the forbidden dependency.
- `code` anchors an entity to its implementation. If the posting symbol disappears, its anchor fails to resolve.
- `verified_by` identifies evidence such as a test that submits an unbalanced entry. AEL checks that the verifier resolves. Read its assertions and run the test separately.

Run `ael contract <file>` before editing to see the file's owner, restrictions and verifiers. Follow an ID with `ael inspect <id>` or read the reasons behind a choice with `ael history <id>`.

## What a passing check covers

AEL checks field types, references and the rules in `ael doc rules`. It sees dependencies in indexed imports and declared relationships. A dependency injected at runtime can escape both. See `ael doc languages` for the languages AEL indexes.

`ael lock` records anchored signatures, verifiers and `@ael-label` sections. A change to a locked item raises a drift error. A function body can change under the same signature, and an unchanged test can still fail. Review ordering, failure behavior and other prose against the implementation.

## Who accepts changes

When the base revision contains `.ael/`, an unaccepted change under it exits 3 (`spec/readonly`). The base defaults to `HEAD`. Replacing the lock changes the spec too. During coding tasks, agents leave the spec and locked verifiers alone and bring any required change to a human reviewer.

**Human reviewers only.** After reviewing the diff, a reviewer can accept a spec edit for one check with `ael check --allow-spec-edit`, for a commit with `git -c ael.allowSpecEdit=true commit`, or for Claude Code hooks by starting the session with `AEL_ALLOW_SPEC_EDIT=1`. The standalone check ignores that variable. Acceptance leaves all other rules in force.

Require review of `/.ael/` and the CI gate through `CODEOWNERS`. See `ael doc workflow` for lock review, pull requests and migrations.

## Layout

```text
.ael/
├── kcl.mod            # package manifest, packs and ignore globs
├── system.k           # claims that span subsystems
├── <subsystem>/*.k    # local entities and bindings
├── ext/*.k            # repo-local schema extensions
├── changes/<slug>.k   # one active migration
├── ael.lock           # written by ael lock
└── .gen/              # generated schemas, excluded from commits
```

Start with `ael setup` to install agent skills and initialize the spec, or `ael init` for manual authoring. Use `ael doc onboarding` to map an existing repository and `ael doc authoring` to decide which claims to keep.
