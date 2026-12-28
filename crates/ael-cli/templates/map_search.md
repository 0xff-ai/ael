{% import "rules.md" as facts -%}
# Matches: {{ search.keywords.join(" ") }}
{%- if search.corpus_status == CorpusStatus::Partial %}

> **Warning:** The spec compiled partially. Entities that failed to compile are missing. Run `ael check` for details.
{%- endif %}
{%- if !search.unmatched.is_empty() %}

No match: {{ search.unmatched.join(", ") }}
{%- endif %}
{%- for term in search.terms %}
{% if loop.first %}
{% endif %}- **{{ crate::render::md_cell(term.title) }}**: {{ crate::render::md_cell(term.statement) }}{% if !term.avoid.is_empty() %} (avoid: {{ self::avoid_list(term) }}){% endif %}
{%- endfor %}
{%- for m in search.matches %}
{% if loop.first %}
{% endif %}- `{{ m.entity }}` — {{ crate::render::md_cell(m.statement) }}
  {{- facts::holds_in(m.holds_in) }}
  {%- if let Some(location) = self::location(m) %}
  - {{ location }}
  {%- endif %}
{%- endfor %}

{% if search.matches.is_empty() -%}
Nothing in the spec matches. Try synonyms, broader words or likely identifiers.
{%- else -%}
{% if search.omitted > 0 %}{{ search.omitted|plural("weaker match", "weaker matches") }} left out. {% endif %}Expand an ID with `ael inspect <id>`, or a component with `ael map <id>`. Before you edit a file, run `ael contract <file>`.
{%- endif %}
