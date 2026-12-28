import ael

schema OpExt[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype = "op_ext"
