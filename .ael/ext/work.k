import packs.work as work

# Repo-local additive extension of `work.WorkItemKind`.
type AelWorkKind = work.WorkItemKind | "eval"

# Subsystem or surface area tag for AEL backlog items.
type AelWorkArea = "model" | "kcl" | "ast" | "engine" | "cli" | "workbench" | "evals" | "site"

schema WorkItem[slug: str](work.Item):
    """AEL repo-local `work.Item` subclass narrowing `kind`, `priority`, and `status` and adding `area`."""
    id = slug
    kind: AelWorkKind
    priority: work.WorkPriority
    status: work.WorkStatus = "proposed"
    area?: AelWorkArea
