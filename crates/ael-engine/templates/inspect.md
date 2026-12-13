{% include "compile_warning.md" -%}
# Context: {{ title }}
{%- if empty_entities %}

_No matching entities found._
{%- else %}
{%- if !must_not_violate_boundaries.is_empty() || !must_not_violate_effects.is_empty() || !invariants.is_empty() %}

## Must not violate
{% for line in must_not_violate_boundaries %}
- {{ line }}
{%- endfor %}
{% for line in must_not_violate_effects %}
- {{ line }}
{%- endfor %}
{% for inv in invariants %}
- `{{ inv.key }}`{{ inv.category }}: {{ inv.statement }}
{%- for detail in inv.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- if !verifiers.is_empty() %}

## Verify after editing
{% for verifier in verifiers %}
- `{{ verifier.target }}`{% if let Some(loc) = verifier.loc %} (`{{ loc }}`){% endif %}{{ verifier.badges }}
{%- for (claim, purpose) in verifier.claims %}
  - `{{ claim }}`{% if let Some(text) = purpose %} — {{ text }}{% endif %}
{%- endfor %}
{%- endfor %}
{%- if verifiers_omitted > 0 %}
- _+{{ verifiers_omitted }} more verifier(s) — pass `--max-tokens 0`_
{%- endif %}

_AEL lists the declared bindings. Check each assertion against the full claim and run the relevant tests separately._
{%- endif %}
{%- if has_anchors_or_behavior %}

## Anchors & behavior
{%- if !related_anchors.is_empty() || !unresolved_anchors.is_empty() %}
{% for a in related_anchors %}
- `{{ a.anchor }}` (`{{ a.entity }}`) → `{{ a.file }}:{{ a.start_line }}-{{ a.end_line }}`{{ a.badges }}
{%- endfor %}
{%- if related_anchors_omitted > 0 %}
- _+{{ related_anchors_omitted }} more related anchor(s) — pass `--max-tokens 0`_
{%- endif %}
{% for a in unresolved_anchors %}
- `{{ a.anchor }}` (`{{ a.entity }}`) → [UNRESOLVED — symbol missing or ambiguous]
{%- endfor %}
{%- if let Some(legend) = anchor_legend %}

_Legend: {{ legend }}._
{%- endif %}
{%- endif %}
{%- if !snippets.is_empty() %}

### Snippets
{% for s in snippets %}
#### `{{ s.anchor }}` (`{{ s.file }}:{{ s.start_line }}-{{ s.end_line }}`{% if s.truncated %} [TRUNCATED]{% endif %})
```{{ s.lang }}
{{ s.body }}
```
{% endfor %}
{%- endif %}
{%- for (heading, items) in entity_sections %}
{%- if !items.is_empty() %}

### {{ heading }}
{% for item in items.iter() %}
- {{ item.headline }}
{%- for detail in item.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- endfor %}
{%- endif %}
{%- if !callee_gates.is_empty() %}

### Conditions on other operations in the call graph
{% for gate in callee_gates %}
- {{ gate }}
{%- endfor %}
{%- endif %}
{%- if !rationale_items.is_empty() || !tradeoff_blocks.is_empty() %}

## Rationale
{% for item in rationale_items %}
- {{ item.headline }}
{%- for detail in item.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{% for block in tradeoff_blocks %}
{{ block }}
{%- endfor %}
{%- endif %}
{%- if let Some(footer) = omitted_footer %}

_{{ footer }}_
{%- endif %}
{%- endif %}
