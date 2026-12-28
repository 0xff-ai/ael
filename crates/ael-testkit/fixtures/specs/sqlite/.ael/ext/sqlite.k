"""SQLite-specific AEL extensions."""
import ael

schema FileFormat[slug: str](ael.Interface):
    """On-disk binary format with strict cross-version backward compatibility."""
    id = slug
    subtype: str = "file_format"
    mechanism = "format"
    min_reader_version: str

    check:
        len(min_reader_version) > 0, "file format must declare min_reader_version"
