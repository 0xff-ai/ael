# AEL documentation (`ael doc`)

## Guides
{% for g in guides %}- `{{ g.slug }}` — {{ g.description }}
{% endfor %}
## Reference
- `schema` — compact index of KCL schemas in `ael`, `ael.ref`, `ael.impl`, `ael.change`, `packs.security` (`--full` for tables)
- `rules` — every rule by severity and waivability (`--full` for full guidance)
- Rule categories: {{ categories }}
- `languages` — supported languages, file extensions, label comments, and import routing

## Examples
- `ael doc authoring` — one guide
- `ael doc Component impl.Bind kcl.mod` — compact KCL templates and guides in one call
- `ael doc arch/forbidden-dep` — severity, waivability, and fix for one rule
