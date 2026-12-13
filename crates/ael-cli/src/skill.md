# Working with AEL

Follow the section that matches your task. Read each guide it calls for in
full. If a command's output cuts off, fetch the remaining lines.

## Change code or maintain an existing spec

1. Run `ael map`. Before editing a file, run `ael contract <file>`. Respect
   forbidden dependencies, locked signatures and the tests listed there.
   Use `ael inspect <id>` for related facts and `ael history <id>` for decisions.
   If a needed detail is omitted, run `ael inspect <id> --max-tokens 0`.
2. For a code change, leave the spec and its verifiers intact. For an authorized
   spec change, read the closest comparable declaration and its bindings.
   Change only the affected facts. Reuse existing rules by reference.
   Check exceptions against the code and evidence against the actual assertions.
   Look up unfamiliar fields with `ael doc <Kind>`. If you have no comparable
   example for the behavior you need to describe, read `ael doc authoring`.
3. Run `ael check`. Review the affected contracts again. For a spec change,
   also follow the draft checks below.

## Write the first spec

Use this section if you have only a manifest or a starter file. For a proposal,
stop before writing files. When drafting, run `ael init` if `.ael/kcl.mod` is missing.

- **Existing code.** Read `ael doc onboarding authoring`. Use `ael scan`
  with `--path` or `--limit`. Draft ownership and compare it with `ael reconcile`.
  Require evidence of intent before declaring a dependency forbidden.
- **New project.** Read `ael doc authoring`. Declare boundaries and decisions
  before implementation. Attach source and tests with `impl.Bind` as they land.

## Check a draft

Run `ael audit`. Review each open topic with `ael audit --only <topic>`
or read its spilled JSONL. Narrow by `--component <id>` or inspect claims
with `--only evidence --file <path>`. Fix defects. For a justified exception,
run `ael audit keep <id> --reason "..."`. Re-run `ael audit` after edits.
Check coverage and review exceptions with `ael audit report`. Use `ael check`
for structural and lock checks. Never expand ignores to silence findings.

Read `ael contract <file>` for the code you covered. Cut repeated guarantees
and internal steps. Check every return path, including forced and deferred
work. Keep each condition with the promise it limits.

Run `ael inspect <id>` for each claim you link to a test. Read the actual
assertion. A test of one branch cannot establish what happens on the others.
If the test could pass while the claim fails, remove the draft link.
Rewording `purpose` leaves the same claim attached. If asked what the test
shows, report the observation and its limits. That answer needs no new
requirement. Correct the draft and check again.

For a draft, stop there. When finalizing reviewed bindings, run `ael lock`
and then `ael check --strict --depth`. Say which tests you ran. Resolving
their names does not run them.

## Protect accepted work

If `ael check` exits 3, read `ael doc model/readonly-spec`. Stop editing the
spec. Show the user which files changed and ask them to review the changes.
Leave their edits intact. Never pass `ael check --yes` yourself or accept a
prompt for them. The user can accept an intentional change at the terminal
prompt for one run of `ael check`.

Run `ael doc` for the offline reference.
