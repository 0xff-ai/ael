{% macro ids(label, list) -%}
{%- if !list.is_empty() %}
{{ label }}: {{ list|join(", ") }}
{%- endif %}
{%- endmacro -%}
# {{ c.id }}: {{ crate::render::md_cell(c.title) }}{% if let Some(parent) = c.parent %} (in {{ parent }}){% endif %}
{%- if c.corpus_status == CorpusStatus::Partial %}

> **Warning:** The spec compiled partially. Entities that failed to compile are missing. Run `ael check` for details.
{%- endif %}
{%- if !c.statement.is_empty() %}

{{ crate::render::md_cell(c.statement) }}
{%- endif %}
{# #}
{{- ids("Files", c.owns) }}
{{- ids("Contains", c.contains) }}
{{- ids("Used by", c.used_by) }}
{{- ids("Uses", c.uses) }}
{{- ids("Must not import", c.forbids) }}
{{- ids("Operations", c.operations) }}
{{- ids("States", c.states) }}
{{- ids("Flows", c.flows) }}
{{- ids("Invariants", c.invariants) }}
{{- ids("Decisions", c.decisions) }}

Expand an ID with `ael inspect <kind>.<id>`. To search across all entity kinds instead, pass multiple keywords: `ael map <keywords...>`. Before you edit a file, run `ael contract <file>`.
