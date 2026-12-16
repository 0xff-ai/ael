{% macro rejected(items) -%}
{%- if !items.is_empty() %}
- **Rejected alternatives:**
{%- for (name, reason) in items.iter() %}
  - `{{ name }}`: {{ reason }}
{%- endfor %}
{%- endif %}
{%- endmacro -%}
{% include "compile_warning.md" -%}
# History: `{{ report.entity }}`

- **Kind:** {{ kind }}
{%- if let Some(sub) = report.subtype %}
- **Subtype:** `{{ sub }}`
{%- endif %}
{%- if let Some(owner) = report.owning_component %}
- **Owning component:** `{{ owner }}`
{%- endif %}
{%- if let Some(defined_at) = report.loc %}
- **Defined at:** `{{ defined_at.file.display() }}:{{ defined_at.line }}`
{%- endif %}
{%- if let Some(stmt) = report.headline %}
- **Statement:** {{ stmt }}
{%- endif %}
{%- if let Some(desc) = report.description %}
- **Description:** {{ desc }}
{%- endif %}
{%- if let Some(rat) = report.rationale %}
- **Rationale:** {{ rat }}
{%- endif %}
{{- rejected(report.rejected_alternatives) }}
{%- if let Some(body) = self_tradeoff_body %}
{{ body }}
{%- endif %}
{%- if (report.entity.kind != EntityKind::Decision && report.entity.kind != EntityKind::Tradeoff) || !report.governing_decisions.is_empty() %}

## Governing decisions
{%- if report.governing_decisions.is_empty() %}

_No live governing `Decision` entities._
{%- else %}
{%- for dec in report.governing_decisions %}

### `{{ dec.key }}`

- **Statement:** {{ dec.statement }}
- **Rationale:** {{ dec.rationale }}
{{- rejected(dec.rejected_alternatives) }}
{%- endfor %}
{%- endif %}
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
{%- if !report.assumptions.is_empty() %}

## Linked assumptions
{% for asm in report.assumptions %}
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
{%- for c in commits %}
- `{{ c.short_hash }}` ({{ c.date }}, {{ c.author }}) **{{ c.event }}**{{ c.matched_names }}: {{ c.subject }}
{%- for line in c.body_lines %}
  > {{ line }}
{%- endfor %}
{%- endfor %}
{%- if omitted_bodies > 0 %}

_Pass `--full` to include commit bodies ({{ omitted_bodies }} commit(s) have body text)._
{%- endif %}
{%- endif %}
