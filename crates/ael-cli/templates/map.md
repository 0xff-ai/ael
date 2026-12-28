# System map: {{ map.system }}
{%- if let Some(sys) = map.context.system %}

{{ crate::render::md_cell(sys.statement) }}
{%- endif %}
{%- if map.corpus_status == CorpusStatus::Partial %}

> **Warning:** The spec compiled partially. This map shows the entities that compiled. Run `ael check` for details.
{%- endif %}

{{ map.total_entities|plural("entity", "entities") }} | pins: {{ map.pin_status.label() }} | unverified gaps: {{ map.unverified_gaps }}
{%- if !top_level.is_empty() %}
Top-level components: {{ top_level.join(", ") }}
{%- endif %}
{%- if !map.context.terms.is_empty() %}
Terms: {% for term in map.context.terms %}{{ crate::render::md_cell(term.title) }}{% if !loop.last %}, {% endif %}{% endfor %}
{%- endif %}

Before you edit a file, run `ael contract <file>`. To search across all entity kinds, pass multiple keywords, synonyms and likely identifiers: `ael map write busy lock timeout`. Passing a component ID prints that component's neighborhood: `ael map <id>`. Before you finish, run `ael check`.
