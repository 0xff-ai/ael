import ael

schema BaseOp[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    base_tag: str = "v1"

schema ChildOp[comp: ael.ComponentRef, slug: str](BaseOp):
    subtype = "child_op"
    priority: int = 10

schema DomainState[comp: ael.ComponentRef, slug: str](ael.State):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype = "domain_state"
    sharded: bool = True

schema DomainConfig[comp: ael.ComponentRef, slug: str](ael.Config):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype = "domain_config"
    hot_reload: bool = True
