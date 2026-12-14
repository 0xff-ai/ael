# RFC-0008 · Canonical metamodel and TypeSpec

## Two choices that can coexist

Which language defines the schema? Which form represents an evaluated document? Choosing TypeSpec to describe types does not inherently change the answer to the second question. [RFC-0005](../0005-authoring-forms/) proposes a KCL document boundary. Evaluate a different source for the declarations consumed there without moving that boundary.

## Trial

Keep the checked-in KCL definitions authoritative during the experiment. Choose a narrow slice containing Component, Operation, State, a specialized Redis operation, a read relationship and an implementation binding. Capture the required fields, discriminators, endpoint types and documentation. Produce candidate KCL declarations and an interchange schema from one TypeSpec model. Compare a Rust consumer against the same examples before expanding generation.

A Redis operation reading a buffer illustrates the hard part. The endpoint must be a State, the state must exist and its owner must permit the access. A field declared as a string cannot establish all three properties. Explicitly allocate each check to schema validation, reference resolution or graph rules. Document any residual handwritten validation. Avoid maintaining the same constraint in two sources.

## Evidence required

- Rebuild from a clean checkout twice and compare generated artifacts byte for byte.
- Exercise omitted defaults, unknown subtypes, dangling handles, wrong target kinds and a failed domain constraint. Record where each error points.
- Compare generated documentation and editor navigation with authored KCL. Trace a diagnostic back to the original document.
- Verify that installed CLI and browser verification remain offline and do not require a generator runtime.

Staying with KCL has the smallest toolchain. A Rust-owned schema could simplify the native implementation while making independent schema extension harder. Adopt generation only if another consumer demonstrably benefits and semantic parity survives a schema change. Defer an overlay until we can describe a real generation boundary and its owners. This proposal records an experiment, not a decision to switch languages.
