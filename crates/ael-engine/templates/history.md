{% include "compile_warning.md" -%}
# History: `{{ entity }}`
{% if let Some(sub) = subtype %}
- **Subtype:** `{{ sub }}`
{%- endif %}
{%- if let Some(al) = aliases %}
- **Aliases:** {{ al }}
{%- endif %}
{%- if let Some(owner) = owning_component %}
- **Owning component:** `{{ owner }}`
{%- endif %}
{%- if let Some(defined_at) = loc %}
- **Defined at:** `{{ defined_at }}`
{%- endif %}
{%- if let Some(stmt) = headline %}
- **Statement:** {{ stmt }}
{%- endif %}
{%- if let Some(desc) = description %}
- **Description:** {{ desc }}
{%- endif %}
{%- if let Some(rat) = rationale %}
- **Rationale:** {{ rat }}
{%- endif %}
{%- if !rejected_alternatives.is_empty() %}
- **Rejected alternatives:**
{%- for alt in rejected_alternatives %}
  - `{{ alt.name }}`: {{ alt.reason }}
{%- endfor %}
{%- endif %}

## Governing decisions
{% if governing_decisions.is_empty() %}
_No live governing `Decision` entities._
{%- else %}
{% for dec in governing_decisions %}
### `{{ dec.key }}`

- **Statement:** {{ dec.statement }}
- **Rationale:** {{ dec.rationale }}
{%- if !dec.rejected_alternatives.is_empty() %}
- **Rejected alternatives:**
{%- for alt in dec.rejected_alternatives %}
  - `{{ alt.name }}`: {{ alt.reason }}
{%- endfor %}
{%- endif %}
{% endfor %}
{%- endif %}
{%- if !bounds.is_empty() %}

## Quantitative bounds
{% for b in bounds %}
- {{ b }}
{%- endfor %}
{%- endif %}
{%- if !tradeoff_blocks.is_empty() %}

## Structural tradeoffs
{% for block in tradeoff_blocks %}
{{ block }}
{%- endfor %}
{%- endif %}
{%- if !assumptions.is_empty() %}

## Linked assumptions
{% for asm in assumptions %}
- `{{ asm.key }}` [{{ asm.status }}]: {{ asm.statement }} _(if broken: {{ asm.if_broken }})_
{%- endfor %}
{%- endif %}
{%- if !active_changes.is_empty() %}

## Active changes
{% for chg in active_changes %}
- `{{ chg.id }}` ({{ chg.relations }}, base `{{ chg.base }}`): {{ chg.statement }} — {{ chg.rationale }}
{%- endfor %}
{%- endif %}

## Git provenance
{% if let Some(note) = git_note %}
_{{ note }}_
{%- else %}
{% for c in commits %}
- `{{ c.short_hash }}` ({{ c.date }}, {{ c.author }}) **{{ c.event }}**{{ c.matched_names }}: {{ c.subject }}
{%- for line in c.body_lines %}
  > {{ line }}
{%- endfor %}
{%- endfor %}
{%- if omitted_bodies > 0 %}

_Pass `--full` to include commit bodies ({{ omitted_bodies }} commit(s) have body text)._
{%- endif %}
{%- endif %}
