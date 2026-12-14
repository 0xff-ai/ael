"""Metadata for a proposal outside the live specification."""
import ael

schema Proposal[slug: str]:
    id: str = slug
    title: str
    status: "draft" | "accepted" | "rejected" | "superseded" = "draft"
    document: str = "README.md"
    abstract: str
    affects: [ael.Ref] = []
    depends_on: [str] = []
    supersedes: [str] = []

    check:
        len(id.strip()) > 0 and len(title.strip()) > 0 and len(abstract.strip()) > 0
        isunique(depends_on) and isunique(supersedes)
