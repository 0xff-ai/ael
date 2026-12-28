"""Built-in Security Pack — Execution privilege, data integrity/confidentiality, and sanitizer bindings.

Enable with `[ael] packs = ["security"]` in `.ael/kcl.mod` and `import packs.security as security`
to activate `security/taint` checks across untrusted inputs, privileged sinks, validated state, and secret data.
"""
import ael

# Component execution privilege tier (`privileged`, `internal`, or `untrusted`).
type Privilege = "privileged" | "internal" | "untrusted"

# Interface or State data trustworthiness (`trusted`, `validated`, or `untrusted`).
type DataIntegrity = "trusted" | "validated" | "untrusted"

# Interface or State data sensitivity (`public`, `internal`, or `secret`).
type Confidentiality = "public" | "internal" | "secret"

schema Label[ref: ael.Ref]:
    """Attaches `privilege`, `integrity`, `confidentiality`, or `sanitizes` annotations to an entity (`security/taint`).

    Several blocks may target one entity. Their `sanitizes` lists are joined, and a repeated `privilege`, `integrity` or `confidentiality` must have the same value.

    An operation takes in untrusted data when its component is `untrusted`, its `exposed_on` interface is `untrusted`, or it reads `untrusted` state.

    Examples
    --------
    ```kcl
    security.Label(ref.Component("vault")) { privilege = "privileged" }
    security.Label(ref.Interface("public_http")) { integrity = "untrusted" }
    security.Label(ref.Component("gateway").operation("verify_jwt")) { sanitizes = [ref.Invariant("auth_required")] }
    ```
    """
    target: ael.Ref = ref
    privilege?: Privilege # Execution privilege tier (`Component` targets only; defaults to `"internal"`).
    integrity?: DataIntegrity # Data trustworthiness (`Interface` or `State` targets only; `"untrusted"` marks a taint source). Unset means `"trusted"`. Only state bound here as `"validated"` or `"trusted"` is protected from untrusted writes.
    confidentiality?: Confidentiality # Data sensitivity (`Interface` or `State` targets only; `"secret"` blocks `"untrusted"` callers). Unset means `"internal"`.
    sanitizes?: [ael.InvariantRef] # In-scope `"security"`/`"safety"` `Invariant`s enforced by an `Operation` to discharge taint. Only `sanitizes` clears taint; `preserves` does not.

    check:
        (privilege or integrity or confidentiality or (sanitizes and len(sanitizes) > 0)), "security.Label must declare at least one of privilege, integrity, confidentiality, or non-empty sanitizes"
        target.kind == "component" if privilege, "security.Label.privilege is only valid on component targets"
        target.kind in ["interface", "state"] if (integrity or confidentiality), "security.Label.integrity and confidentiality are only valid on interface or state targets"
        target.kind == "operation" if (sanitizes and len(sanitizes) > 0), "security.Label.sanitizes is only valid on operation targets"
