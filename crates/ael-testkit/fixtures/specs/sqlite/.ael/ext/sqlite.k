"""SQLite-specific AEL extensions."""
import ael

schema Pragma[comp: ael.ComponentRef, slug: str](ael.Config):
    """A SQLite PRAGMA directive scoped to connection, database, or compile time."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype: str = "pragma"
    pragma_scope: "connection" | "database" | "compile_time" = "connection"

schema FileFormat[slug: str](ael.Interface):
    """On-disk binary format with strict cross-version backward compatibility."""
    id = slug
    subtype: str = "file_format"
    mechanism = "format"
    min_reader_version: str

    check:
        len(min_reader_version) > 0, "file format must declare min_reader_version"
