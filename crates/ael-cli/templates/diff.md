# AEL change review (`{{ base }}..{{ head }}`)

Status: {{ status }}{% if let Some(verdict) = gate %} | **Gate:** {{ verdict }}{% endif %}
{%- if !breaking_changes.is_empty() %}

## Breaking changes
{% for reason in breaking_changes %}
- {{ reason }}
{%- endfor %}
{%- endif %}
{%- if !contract_text_changes.is_empty() %}

## Contract text changed — review required
{% for ctc in contract_text_changes %}
- `{{ ctc.key }}`:
  - before: {{ ctc.before }}
  - after:  {{ ctc.after }}
{%- endfor %}
{%- endif %}
{%- if !pinned_changes.is_empty() %}

## Pinned changes — review required
{% for d in pinned_changes %}
- **[{{ d.badge }}]** {{ d.kind }} `{{ d.target_short }}` on `{{ d.entity }}`{% if let Some(file) = d.file %} (`{{ file }}`){% endif %} — {{ d.detail }}
{%- endfor %}
{%- endif %}
{%- if !added_gaps.is_empty() %}

## Verification gaps added — review required
{% for gap in added_gaps %}
- `{{ gap.key }}` — {{ gap.reasons }}
{%- endfor %}
{%- endif %}
{%- if !review_waivers.is_empty() %}

## Waivers — review required
{% for w in review_waivers %}
- `[{{ w.change_id }}]` `{{ w.rule }}`{% if w.applied %} — suppressed a finding{% endif %}
{%- for line in w.terms %}
  - {{ line }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- if !active_changes.is_empty() %}

## Active changes
{% for chg in active_changes %}
- `{{ chg.id }}` (base `{{ chg.base }}` | {{ chg.deprecates.len() }} deprecated | {{ chg.waivers.len() }} waiver(s)) — {{ chg.statement }}
{%- endfor %}
{%- endif %}
{%- if semantic_entries.is_empty() %}

_No semantic AEL changes._
{%- else %}

## Semantic changes
{%- if let Some(note) = granularity_note %}

> **Review note (granularity):** {{ note }}
{%- endif %}
{% for entry in semantic_entries %}
- {{ entry.headline }}
{%- for line in entry.field_lines %}
{{ line }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- if self.has_impact() %}

## Impacted invariants & decisions
{% for inv in impacted_invariants %}
- Invariant: `{{ inv }}`
{%- endfor %}
{% for dec in impacted_decisions %}
- Decision: `{{ dec }}`
{%- endfor %}
{%- endif %}

## Code reconciliation & drift
{%- if self.drift_is_clean() %}

- Clean: no unmapped files or boundary violations detected.
{%- else %}
{% if !non_invariant_drift.is_empty() %}
{% for d in non_invariant_drift %}
- **[{{ d.severity }}]** `{{ d.rule }}`{% if let Some(loc) = d.loc %} (`{{ loc }}`){% endif %}: {{ d.message }} (`ael doc {{ d.rule }}`)
{%- endfor %}
{%- endif %}
{%- if !invariant_groups.is_empty() %}
{% for group in invariant_groups %}
- **`{{ group.file }}`**
{%- for sym in group.symbols %}
  - `{{ sym.symbol }}` → {{ sym.invariants }}
{%- endfor %}
{%- endfor %}
{%- endif %}
{%- if !verifiers.is_empty() %}

### Verifiers to run
{% for verifier in verifiers %}
- `{{ verifier }}`
{%- endfor %}
{%- endif %}
{%- if !waived_drift.is_empty() %}

### Waived in this diff
{% for w in waived_drift %}
- `[{{ w.change_id }}]` `{{ w.diagnostic.rule }}`
  {%- if let Some(entity) = w.diagnostic.entity %} on `{{ entity }}`{% endif %} — {{ w.reason }} ({{ w.diagnostic.message }})
{%- endfor %}
{%- endif %}
{%- endif %}
{%- if !unmatched_waivers.is_empty() %}

### Waivers unmatched in this diff
{% for u in unmatched_waivers %}
- `[{{ u.change_id }}]` `{{ u.rule }}` on [{{ u.scope|join(", ") }}] — {{ u.reason }} (unmatched in this diff)
{%- endfor %}
{%- endif %}
