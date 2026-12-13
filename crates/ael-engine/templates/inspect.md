{% include "compile_warning.md" -%}
# Context: {{ title }}
{%- if empty_entities %}

_No matching entities found._
{%- else %}
{%- for item in targets %}
{% if loop.first && item.flow %}### Flows
{% endif %}
- {{ item.headline }}
{%- for detail in item.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- for inv in root_rules %}
- `{{ inv.key }}`{% if !compact %}{{ inv.category }}{% endif %}: {{ inv.statement }}
{%- for detail in inv.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- if !anchors.verifiers.is_empty() %}

## Verify after editing
{% for verifier in anchors.verifiers %}
- `{{ verifier.target }}`{% if let Some(a) = verifier.location %} (`{{ a.file }}:{{ a.start_line }}-{{ a.end_line }}`){% endif %}{{ verifier.badges }}
{%- for (claim, purpose) in verifier.claims %}
  - `{{ claim }}`{% if let Some(text) = purpose %} — {{ text }}{% endif %}
{%- endfor %}
{%- endfor %}
{%- if anchors.verifiers_omitted > 0 %}
- ...
{%- endif %}

_Check each assertion against the full claim. Run the tests separately._
{%- endif %}
{%- if let Some(legend) = anchor_legend %}

_{{ legend }}_
{%- endif %}
{%- if has_anchors_or_behavior %}

{% if !compact %}## Anchors & behavior{% endif %}
{%- if !anchors.related_anchors.is_empty() || !unresolved_anchors.is_empty() %}
{% for a in anchors.related_anchors %}
- `{{ a.location.anchor }}` ({{ self::anchor_span(a.location) }}){% if !compact %} — `{{ a.location.entity }}`{% endif %}{{ a.badges }}
{%- for purpose in a.purposes %}
  - {{ purpose }}
{%- endfor %}
{%- endfor %}
{%- if anchors.related_anchors_omitted > 0 %}
- ...
{%- endif %}
{%- for a in unresolved_anchors %}
- `{{ a.anchor }}` (`{{ a.entity }}`) → [UNRESOLVED — symbol missing or ambiguous]
{%- endfor %}
{%- endif %}
{%- endif %}
{%- if !must_not_violate_boundaries.is_empty() || !must_not_violate_effects.is_empty() || !invariants.is_empty() %}

## Must not violate
{% for line in must_not_violate_boundaries %}
- {{ line }}
{%- endfor %}
{%- for line in must_not_violate_effects %}
- {{ line }}
{%- endfor %}
{%- for inv in invariants %}
- `{{ inv.key }}`{% if !compact %}{{ inv.category }}{% endif %}: {{ inv.statement }}
{%- for detail in inv.details %}
  - {{ detail }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- for inv in inherited %}
{% if loop.first && !compact %}## Neighbors & rationale
{% endif %}- `{{ inv.key }}`{% if !compact %}{{ inv.category }}{% endif %}: {{ inv.statement }}{% if !inv.details.is_empty() %} | {{ inv.details.join(" | ") }}{% endif %}
{%- endfor %}
{%- if has_anchors_or_behavior %}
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
