# Pinning, coverage, and drift

`ael pin` writes `.ael/ael.pins` to lock anchored symbol signatures, bound verifiers, and `@ael-label` sections so unintentional drift fails `ael check`.

## Inspecting pin state

- `ael map`: header shows `pins: present`, `pins: missing`, or `pins: unreadable`. Presence alone does not verify pins.
- `ael inspect <id> --full`: anchor badges show `[PINNED: signature]`, `[PINNED: verifier]`, or `[PINNED: label]`.
- `ael contract <file>`: reports per-signature status (`no pin file`, `not pinned yet`, `signature pinned`, or `signature differs from pins`).

## Drift rules and warnings

- `drift/*` errors fail `ael check` when a pinned signature, verifier, or `@ael-label` section changes.
- `verify/rerun-required` warns that code under a claim changed and bound tests must be executed separately.
- `pin/needs-update` warns that new bindings are not yet recorded in `.ael/ael.pins`. Warnings fail under `--strict`.
- Running `ael pin` updates `.ael/ael.pins` and prints each delta. Updating `.ael/ael.pins` modifies `.ael/` and requires human review (`spec/readonly`).

## Coverage and static limits

- `ael check` coverage counts public source symbols covered by component `owns` globs or explicit `code` anchors. File ownership alone does not pin function signatures; explicit `code` anchors and `verified_by` bindings carry signature and verifier pins.
- `ael vet` complements `ael check` with non-blocking structural signals: live import divergences, component cycles, co-change pairs, unverified entities, and modeling advisories.
- AEL pins signatures, not arbitrary function bodies, and never executes tests or proves prose claims (`statement`, `pre`, `post`). Always run tests separately and review behavioral prose against the diff.
