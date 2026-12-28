{% macro detail_lines(details, indent) -%}
{%- for detail in details.iter() %}
{{ indent }}- {{ detail.text }}
{%- for child in detail.children.iter() %}
{%- if detail.ordered %}
{{ indent }}  {{ loop.index }}. {{ child }}
{%- else %}
{{ indent }}  - {{ child }}
{%- endif %}
{%- endfor %}
{%- endfor %}
{%- endmacro -%}
{% macro rows(items) -%}
{%- for item in items.iter() %}
- {{ item.headline }}
{{- detail_lines(item.details, "  ") }}
{%- endfor %}
{%- endmacro -%}
{% include "compile_warning.md" -%}
{%- if let Some(root) = single_root -%}
# {{ root.heading }}
{%- if let Some(statement) = root.statement %}

{{ statement }}
{%- endif %}
{%- if !root.details.is_empty() %}
{{ detail_lines(root.details, "") }}
{%- endif %}
{%- if let Some(view) = slice %}

## Members
{%- for (kind, members) in view.members %}

**{{ kind }}**
{%- for member in members %}
- `{{ member.entity }}` — {{ self::one_line(member.statement) }}
{%- endfor %}
{%- endfor %}
{%- if !view.components.is_empty() %}

## Components crossed
{%- for entry in view.components %}
- `{{ entry.component }}`{% if !entry.owns.is_empty() %} owns {{ self::code_list(entry.owns.iter()) }}{% endif %}
{%- endfor %}
{%- endif %}
{%- if !view.connected.is_empty() %}

## Connected but not listed
{%- for (connection, reason) in view.connected %}
- `{{ connection.entity }}` — {{ self::one_line(connection.statement) }}
  - {{ reason }}
{%- endfor %}
{%- endif %}
{%- endif %}
{%- else -%}
# Context: {{ title }}
{%- if empty_entities %}

_No matching entities found._
{%- else %}
{{- rows(targets) }}
{%- endif %}
{%- endif %}
{%- if !empty_entities %}
{%- if !restrictions.is_empty() || !invariants.is_empty() %}

## Must not violate
{%- for line in restrictions %}
- {{ line }}
{%- endfor %}
{{- rows(invariants) }}
{%- endif %}
{%- if !verifiers.is_empty() %}

## Verify after editing
{%- for verifier in verifiers %}
- `{{ verifier.target }}`{% if let Some(loc) = verifier.loc %} (`{{ loc }}`){% endif %}{{ verifier.badges }} — verifies {{ verifier.entities }}
{%- endfor %}

_Run these tests separately. AEL resolves anchors only._
{%- endif %}
{%- if !related_anchors.is_empty() || !unresolved_anchors.is_empty() %}

## Anchors & behavior
{%- for a in related_anchors %}
- `{{ a.anchor }}` (`{{ a.entity }}`) → `{{ a.file }}:{{ a.start_line }}-{{ a.end_line }}`{% if !a.foreign_owners.is_empty() %} (owned by {{ self::code_list(a.foreign_owners) }}){% endif %}{% if let Some(kind) = a.pinned %} [PINNED: {{ kind }}]{% endif %}
  {%- if let Some(purpose) = a.purpose %} — {{ purpose }}{% endif %}
  {%- if a.dirty %} [DIRTY]{% endif %}
{%- endfor %}
{%- for a in unresolved_anchors %}
- `{{ a.anchor }}` (`{{ a.entity }}`) → [UNRESOLVED — symbol missing or ambiguous]
{%- endfor %}
{%- if let Some(legend) = anchor_legend %}

_Legend: {{ legend }}._
{%- endif %}
{%- endif %}
{%- if !snippets.is_empty() %}

### Snippets
{%- for s in snippets %}
#### `{{ s.anchor }}` (`{{ s.file }}:{{ s.start_line }}-{{ s.end_line }}`{% if s.truncated %} [TRUNCATED]{% endif %})
```{{ self::code_fence_lang(s.file) }}
{{ s.body.trim_end_matches('\n') }}
```
{% endfor %}
{%- endif %}
{%- for (heading, items) in entity_sections %}
{%- if !items.is_empty() %}

## {{ heading }}
{{- rows(items) }}
{%- endif %}
{%- endfor %}
{%- if !rationale_items.is_empty() %}

## Rationale
{{- rows(rationale_items) }}
{%- endif %}
{%- endif %}
{%- if let Some(view) = neighborhood %}
{%- if !view.relations.is_empty() %}

## Direct relations
{%- for line in view.relations %}
- {{ line }}
{%- endfor %}
{%- endif %}
{%- if !view.decisions.is_empty() %}

## Governing decisions
{%- for decision in view.decisions %}
- `{{ decision.key }}` — {{ decision.title.replace("\n", " ") }} (`ael history {{ decision.key }}`)
{%- endfor %}
{%- endif %}

{{ view.omitted }} neighbor{% if view.omitted != 1 %}s{% endif %} omitted. Expand with `ael inspect {{ view.query }} --full`.
{%- endif %}
