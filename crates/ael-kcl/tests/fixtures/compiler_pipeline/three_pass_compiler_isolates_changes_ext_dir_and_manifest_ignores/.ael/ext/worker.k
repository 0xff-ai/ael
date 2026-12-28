import ael

schema WorkerOp[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype = "worker_op"
    retries: int = 1
