# RFC-0005 · Canonical and authoring forms

## One meaning across forms

A developer reviewing a small diff wants local type names. A generator wants a predictable object shape. The verifier needs stable identities and explicit endpoints. Requiring all three to use identical syntax has repeatedly forced tradeoffs between readability and validation.

Distinguish the **schema** defining permissible records, the **canonical form** representing a normalized document and the **authoring forms** that produce it. Keep the existing KCL schema as the initial source of truth. Use KCL as the default authoring form and as the representation of normalized records. JSON provides an interchange form. A section experiment can use the same boundary.

## Worked example

A JSON author could supply the following record.

```json
{
  "type": "Operation",
  "id": "aof.flush",
  "relationships": [
    {"type": "Read", "target": "aof.buffer"}
  ]
}
```

In this illustrative vocabulary the canonical document contains an Operation with qualified identity and a separate Read whose source is aof.flush and target is aof.buffer. Resolve the same handles from hierarchical KCL before validation. Keep a source map to the original field for diagnostics. Define one ordering for unordered records while preserving ordered flow steps and parallel edges. Normalize once per input. Run the same schema constraints, graph construction and implementation checks for every form.

A normalized document represents evaluated declarations. Reconstituting comments, KCL expressions and file layout requires retaining the original source. Tools should avoid rewriting an author's files through a canonical export.

## Decision criteria

Require equal graph output on a Redis subsystem, matching errors on a wrong-kind reference and preservation of domain attributes and bindings. No frontend may introduce a private semantic feature. A shared Rust IR would reduce conversion cost but requires a portable schema contract for external authors. Evaluate that tradeoff independently of [schema generation](../0008-canonical-metamodel/).

The [overlay](overlay.k) adds a canonical boundary inside the KCL component. The existing model remains KCL-independent. The experiment leaves CLI and engine dependencies unchanged.
