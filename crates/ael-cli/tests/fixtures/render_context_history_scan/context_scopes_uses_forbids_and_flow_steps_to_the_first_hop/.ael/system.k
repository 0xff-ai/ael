import ael
import ael.impl
import ael.ref


ael.Interface("rdb_format") { mechanism = "format", title = "Fixture", statement = "Snapshot format." }

ael.Component("keyspace") { title = "Fixture", statement = "Keyspace." }

ael.Component("rdb") {
    title = "Fixture", statement = "Snapshot writer."
    implements = [ref.interface("rdb_format")]
    uses = [ael.Use(ref.component("keyspace")) {
        purpose = "Peer-only purpose should stay compact when rdb is not root."
    }]
}

ael.Operation(ref.component("rdb"), "bgsave") {
    title = "Fixture", statement = "Dump RDB snapshot."
    calls = [ref.component("rdb").operation("internal_flush")]
    preserves = [ref.invariant("rdb_internal_inv")]
}

ael.Operation(ref.component("rdb"), "internal_flush") {
    title = "Fixture", statement = "Internal flush helper."
}

ael.Invariant("rdb_internal_inv") {
    category = "safety"
    title = "Fixture", statement = "Internal RDB invariant."
    scope = [ref.component("rdb")]
}

ael.Component("replication") {
    title = "Fixture", statement = "Primary-to-replica streaming."
    uses = [
        ref.component("keyspace"),
        ael.Use(ref.component("rdb")) {
            purpose = "Streams full RDB snapshots on PSYNC2 fallback."
            via = [ref.interface("rdb_format")]
            parts = [ref.component("rdb").operation("bgsave")]
        }
    ]
}

ael.Constraint("pci_isolation") {
    category = "security"
    title = "Fixture", statement = "Only card_vault touches raw PANs."
    scope = [ref.component("card_vault")]
}

ael.Component("card_vault") {
    title = "Fixture", statement = "PCI enclave detokenizing card numbers."
    preserves = [ref.invariant("card_vault_inv")]
}

ael.Invariant("card_vault_inv") {
    category = "security"
    title = "Fixture", statement = "PANs never leave the PCI enclave."
    scope = [ref.component("card_vault")]
}

ael.Component("billing") {
    title = "Fixture", statement = "Invoice calculation subsystem."
    forbids = [ael.Forbid(ref.component("card_vault")) {
        per = [ref.constraint("pci_isolation")]
        reason = "Billing works on opaque tokens only."
    }]
}

ael.Flow("charge_flow") {
    mode = "pipeline"
    title = "Fixture", statement = "Authorize payment."
    steps = [
        ael.Step(ref.component("card_vault")) { action = "Detokenizes PAN inside PCI enclave." },
        "Persists audit record."
    ]
}
