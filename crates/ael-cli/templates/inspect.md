{% macro rows(items) -%}
{%- for item in items.iter() %}
- {{ item.headline }}
{%- for detail in item.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- endmacro -%}
{% include "compile_warning.md" -%}
# Context: {{ title }}
{%- if empty_entities %}

_No matching entities found._
{%- else %}
{{- rows(targets) }}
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
- `{{ a.anchor }}` (`{{ a.entity }}`) → `{{ a.file }}:{{ a.start_line }}-{{ a.end_line }}`{% if let Some(kind) = a.locked %} [LOCKED: {{ kind }}]{% endif %}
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

### {{ heading }}
{{- rows(items) }}
{%- endif %}
{%- endfor %}
{%- if !rationale_items.is_empty() || !tradeoff_blocks.is_empty() || !remaining_gates.is_empty() %}

## Rationale
{{- rows(rationale_items) }}
{%- for block in tradeoff_blocks %}
{{ block }}
{%- endfor %}
{%- for gate in remaining_gates %}
- {{ gate }}
{%- endfor %}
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
