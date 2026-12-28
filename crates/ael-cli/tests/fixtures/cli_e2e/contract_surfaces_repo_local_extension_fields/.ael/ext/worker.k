import ael

schema WorkerOp[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    executor: str = "io_threads"
    durability_stage: str = "media"
