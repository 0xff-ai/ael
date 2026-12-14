import ael.ref
import ext
import packs.work as work

ext.WorkItem("generic_pack_record_and_reverse_refs") {
    title = "Add generic PackRecord IR and Ref reverse-indexing"
    statement = "Store compiled pack instances in a uniform PackRecord table and automatically reverse-index all ael.Ref fields onto target entities."
    kind = "feature"
    priority = "p1"
    status = "done"
    area = "model"
    milestone = work.milestone("packs_and_queries")
    targets = [
        ref.component("ael_model")
        ref.component("ael_kcl")
    ]
    motivated_by = [ref.decision("in_memory_btreemap_graph")]
    plan = "Generalize _collect.k and Graph to emit PackRecord entries with (pack, schema, base_schema, id, refs, fields, loc) and populate reverse_pack_refs so inspect, contract, and Workbench surface any pack automatically."
    links = ["docs/design/packs-and-queries.md"]
}

ext.WorkItem("pack_agnostic_ael_query_cli") {
    title = "Add pack-agnostic ael query and inspect/contract surfacing"
    statement = "Ship ael query <schema> with --where, --target, and --jsonl over the cached Graph, and surface reverse-indexed pack records in ael inspect and ael contract."
    kind = "feature"
    priority = "p1"
    status = "done"
    area = "cli"
    milestone = work.milestone("packs_and_queries")
    depends_on = [work.item("generic_pack_record_and_reverse_refs")]
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [
        ref.requirement("per_file_edit_contracts")
        ref.decision("cli_first_without_mcp")
    ]
    acceptance = [
        "ael query work.Item --where priority=p0 --target component.ael_engine runs in-memory without invoking kcl-runner."
        "ael inspect <entity> renders a Linked pack records section grouped by base_schema."
        "ael contract <file> surfaces compact p0/p1 linked work items on touched components and invariants."
    ]
    links = ["docs/design/packs-and-queries.md"]
}

ext.WorkItem("compile_cached_kcl_views") {
    title = "Support compile-cached native KCL views in ael query"
    statement = "Allow packs and repos to declare named KCL list-comprehension views evaluated during compilation and queried via ael query --view <name>."
    kind = "feature"
    priority = "p2"
    status = "done"
    area = "kcl"
    milestone = work.milestone("packs_and_queries")
    depends_on = [work.item("pack_agnostic_ael_query_cli")]
    targets = [
        ref.component("ael_kcl")
        ref.component("ael_model")
        ref.component("ael_cli")
    ]
    links = ["docs/design/packs-and-queries.md"]
}

ext.WorkItem("workbench_pack_records_and_capability_views") {
    title = "Surface pack records and capability views in Workbench"
    statement = "Export pack_records in ael-wasm snapshots and render Entity Drawer linked records, milestone blast-radius highlights, and capability-driven Board/DAG/Heat Map views."
    kind = "feature"
    priority = "p2"
    status = "proposed"
    area = "workbench"
    milestone = work.milestone("packs_and_queries")
    depends_on = [work.item("generic_pack_record_and_reverse_refs")]
    targets = [
        ref.component("ael_wasm")
        ref.component("workbench_ui")
    ]
    motivated_by = [ref.requirement("live_and_browser_workbench")]
    links = ["docs/design/packs-and-queries.md"]
}

ext.WorkItem("agent_writable_work_pack_policy") {
    title = "Decide read-only spec policy for agent-filed .ael/work/ items"
    statement = "Determine whether coding agents may append or edit .ael/work/*.k to flag and defer discovered work without tripping spec/readonly on architectural files."
    kind = "research"
    priority = "p1"
    status = "done"
    area = "engine"
    milestone = work.milestone("packs_and_queries")
    targets = [ref.component("ael_engine")]
    motivated_by = [
        ref.requirement("read_only_spec_trust_model")
        ref.invariant("readonly_spec_fail_closed")
    ]
    links = ["docs/design/packs-and-queries.md"]
}
