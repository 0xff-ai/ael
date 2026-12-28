import ael

schema RootExt[slug: str](ael.Component):
    id = slug
    subtype = "root_ext"
