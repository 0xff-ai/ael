# Brownfield onboarding

Start with the change a maintainer would most want to catch. Follow it from the caller to the code that enforces the rule and the assertion that would fail. Use `ael doc authoring` for the worked example and the checks to make before you finish.

For a **scoped draft**, stay within the requested files. Model just that boundary. Report unrelated unowned files separately. Leave the manifest and ignore list intact. A partial draft can be useful while the repository still fails `ael check`.

## Find the owners

1. Read the relevant public promises, design decisions and source. Check entry points, build manifests, deployment units, CI and `CODEOWNERS` for responsibility. Where the code and the stated intent differ, report the discrepancy with both locations. Do not promise behavior the code lacks.
2. Run `ael scan --path <prefix> --limit 15`. Use `--group-by file` in a flat directory. Continue a table with `--section <name> --offset <N>`. Use `--anchors` on a file to find exact code and test names. Check callers directly where imports miss a relationship.
3. Run `ael init` if `.ael/kcl.mod` is missing and you are writing a spec. Start `.ael/system.k` with components and `impl.Bind` ownership. Split where ownership, a dependency rule or a trust boundary changes. A parent can group components without owning files. Children inherit prohibitions. Use `visibility = "internal"` to restrict access from outside the parent.
4. Choose globs a maintainer would apply to the next file. For example, `src/plugins/**` can own future plugins with narrower globs for children. In a flat source tree, list the files that belong together. Never invent a catch-all component or ignore unowned code to make a check pass. Review generated and vendored files against the project's coverage policy.

## Check the dependencies

Run `ael reconcile` even on a partial draft. Use `--component <id>` to narrow the report. Compare observed imports, unused declarations, cycles, ownership gaps and files that change together with the intent you found.

- If the dependency belongs, add `uses`. Use `ael.Use` to record a reason, a specific interface or a dependency on part of the target. Trace the call before adding `via`. The provider or its child must implement that interface. A bare component reference is enough when that is all you know.
- Declare direct calls on the caller. `ael reconcile` lists them under the dependency even if the source has no direct import. `ael contract` shows calls from operations bound to that file. Keep `Use.parts` for additional dependencies on state, settings or operations reached indirectly.
- If the edge is accidental, report it. Redraw a misplaced boundary and reconcile again. For an agreed migration, see `ael doc workflow` for temporary waivers.
- Add `forbids` only where a documented rule or confirmed design decision rules out a dependency. A missing import cannot establish that intent. Keep the individual prohibitions and reference a shared reason with `per`.
- Before deleting an apparently unused dependency, check runtime loading, callbacks, generated code and calls from outside the repository. A public command needs no incoming call in the graph.

## Follow the costly changes

Use incident fixes, tests, contentious decisions, frequent changes and exposed inputs to choose the next contract. A utility may need only ownership. A storage change may require separate promises for append, sync and recovery. Let the differences in obligations determine the detail.

- Look for effects in the implementation as well as imports. A filesystem write, a clock read or a call through a process boundary can hide behind a local helper. Keep the effect or externally visible outcome. Bind the helper if its identity matters.
- Trace each normal return, failure and exception before writing a guarantee. A switch that disables removal under memory pressure says nothing about whether a stale entry is visible to a reader. Check each policy separately. Distinguish “the reader sees no entry” from “the service deleted the entry”. Check administrative and replay paths for exceptions.
- Use `Requirement` for an outcome callers rely on, `Constraint` for an imposed limit and `Invariant` for a property the implementation must preserve. Give constraints and invariants a nonempty `scope`. Naming a whole component puts the rule on all its files. Scope a local rule to the affected operation.
- Record a `Decision` when the evidence explains a choice a future editor might reverse. Use `Assumption` only for a premise the system relies on. Report unknown defaults, disputed intent and missing test coverage as gaps.
- For a local extension, show the bad declaration it would catch. The worker example below checks access to shared state.

## Check an input boundary

When an external input can reach protected state, trace the validation before deciding whether to enable the security pack. Run `ael doc security.Bind security/taint`. Reuse an existing check if it already protects the boundary. Do not turn the pack on merely because a repository accepts input.

For example, the ledger in `ael doc authoring` accepts batches from outside the service. In a scratch copy of that example, include `"security"` in `[ael] packs` in `.ael/kcl.mod`. Put the following in `.ael/boundary.k`.

```kcl
import ael.ref
import packs.security as security

security.Bind(ref.interface("posting_api")) { integrity = "untrusted" }
security.Bind(ref.component("ledger").state("journal")) { integrity = "validated" }
```

Run `ael check`. The `security/taint` finding shows a path from the interface to the journal. `preserves` alone does not declare the validation step. If the operation checks totals before writing on every path, record that fact in `.ael/validation.k`.

```kcl
import ael.ref
import packs.security as security

security.Bind(ref.component("ledger").operation("post_entry")) {
    sanitizes = [ref.invariant("balanced_double_entry")]
}
```

Check again. The finding clears because the declared path now goes through a validation step. AEL checks the declarations. You still need evidence that the implementation rejects invalid batches.

## Check a worker handoff

Suppose the ledger runs decoders and writers inside one component. A decoder may ask a writer to post a batch. It may never read or write the journal directly. Every direct write to this journal uses I/O. Component ownership alone cannot distinguish the two workers.

In a scratch copy of the ledger example, put this rule in `.ael/ext/journal.k`.

```kcl
import ael

schema JournalOp[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "journal_op"
    executor: "decoder" | "writer"
    _reads = [s.id for s in (reads or [])]
    _writes = [s.id for s in (writes or [])]
    _local = effects if typeof(effects) == "list" else effects?.has or []
    check:
        "ledger::journal" not in _reads + _writes if executor == "decoder", "A decoder cannot read or write the journal"
        "io" in _local if "ledger::journal" in _writes, "A direct journal write requires the io effect"
```

Use `ext.JournalOp` for a decoder and declare its call to `post_entry` with `calls`. The decoder needs no local `io` effect for that call. Give it a direct read of the journal in `reads`. Run `ael check` and confirm it fails. Try a direct write in `writes` instead. Adding `pre` cannot make either declaration valid.

For a writer, declare the journal write and try `effects = ["io"]` or `effects = { has = ["io"] }`. Both should pass. Remove the effect and check again. This rule covers only `JournalOp` declarations. Trace the implementation to find undeclared access, including work delegated to other operations.

## Review the draft

Run `ael audit`. Read each topic with `--only <topic>` or open the listed JSONL file. For each unused setting, ask whether it controls eligibility or changes an outcome. Keep meaningful settings without manufacturing a gate. For each test file, read the assertion behind each binding. If it could pass while the guarantee fails, leave that claim unbound.

Read `ael contract <file>` for the paths you covered. Use `ael inspect <id>` to follow related facts. Remove repeated claims and internal steps that change no decision. Keep conditions, reasons, independent checks and recovery instructions. Run `ael audit` again. Check what changed and whether coverage fell.

Report a concrete change the spec catches, a limit of the evidence and any open questions with source locations. Distinguish references AEL resolved from tests you ran. Review bindings before locking a finished spec. Follow `ael doc workflow` for acceptance.
