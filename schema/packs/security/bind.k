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

schema Bind(ael.Bind):
    """Attaches `privilege`, `integrity`, `confidentiality`, or `sanitizes` annotations to the entity that lists it in `binds` (`security/taint`).

    An entity has at most one `security.Bind`.

    An operation takes in untrusted data when its component is `untrusted`, its `exposed_on` interface is `untrusted`, or it reads `untrusted` state.

    Examples
    --------
    ```kcl
    ael.Component("vault") {
        title = "Vault"
        statement = "Stores signing keys and signs tokens with them."
        binds = [security.Bind {privilege = "privileged"}]
    }
    ael.Interface("public_http") {
        title = "Public HTTP API"
        statement = "Accepts requests from any client on the internet."
        mechanism = "api"
        binds = [security.Bind {integrity = "untrusted"}]
    }
    ael.Operation("verify_jwt") {
        owner = ref.Component("gateway")
        title = "Verify JWT"
        statement = "Rejects a request without a valid token."
        binds = [security.Bind {sanitizes = [ref.Invariant("auth_required")]}]
    }
    ```
    """
    pack: "security" = "security" # Fixed. Names the pack in the compiled output.
    privilege?: Privilege # Execution privilege tier (`Component` or `Extern` only; defaults to `"internal"`).
    integrity?: DataIntegrity # Data trustworthiness (`Interface` or `State` only; `"untrusted"` marks a taint source). Unset means `"trusted"`. Only state bound here as `"validated"` or `"trusted"` is protected from untrusted writes.
    confidentiality?: Confidentiality # Data sensitivity (`Interface` or `State` only; `"secret"` blocks `"untrusted"` callers). Unset means `"internal"`.
    sanitizes?: [ael.InvariantRef] # In-scope `"security"`/`"safety"` `Invariant`s enforced by an `Operation` to discharge taint. Only `sanitizes` clears taint; `preserves` does not.

    check:
        (privilege or integrity or confidentiality or (sanitizes and len(sanitizes) > 0)), "security.Bind must declare at least one of privilege, integrity, confidentiality, or non-empty sanitizes"
