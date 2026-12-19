# Changes and waivers

Use `.ael/changes/<slug>.k` to manage multi-PR migrations, deprecate entities, and attach narrow temporary rule waivers. Delete the change file once the migration completes.

## Declaring a migration

```kcl
import ael.change
import ael.ref

change.Change("retire_legacy_signer") {
    title = "Retire legacy signer"
    statement = "Move payment signing from legacy_signer to kms_signer."
    rationale = "Static signing keys are retired across two PRs."
    base = "main"
    deprecates = [ref.component("legacy_signer")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("gateway")]
            reason = "PR 2 migrates the remaining refund caller."
        }
    ]
}
```

## Scope and eligibility rules

- `deprecates` blocks new references to the deprecated entity compared against `base`. `base` must be a compilable revision for the current CLI.
- `Waiver.scope` matches the entity a finding is attributed to:
  - A forbidden source import (`arch/forbidden-dep`) is attributed to the `Component` that owns the importing file.
  - A declared `calls`, `reads`, or `writes` violation is attributed to the declaring `Operation`.
- Check `ael doc rules` for waiver eligibility. Rules including `spec/*`, `drift/label-modified`, and `drift/verifier-modified` cannot be waived (`spec/invalid-waiver`).
- Adding or editing a `.ael/changes/*.k` file changes the specification and requires human review (`spec/readonly`).
