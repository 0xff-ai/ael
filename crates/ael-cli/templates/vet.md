{% import "pagination.md" as pages -%}
{% macro brief_continuation(page) -%}
{%- if let Some(cmd) = page.next_command %}

_Continue: `{{ cmd }}`_
{%- endif -%}
{%- endmacro -%}
{% macro more(page, section, shown) -%}
{%- if report.selected_section.is_some() %}
{{- pages::continuation(page) }}
{%- else if page.total > shown %}
_Review all with `{{ self.section_command(section) }}`._
{%- endif %}
{%- endmacro -%}
{% macro edges(page) -%}
{%- for row in page.items %}
- {{ row.from }} → {{ row.to }} ({{ self::edge_counts(row, *report.has_c_files, false) }}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- pages::continuation(page) }}
{%- endmacro -%}
# AEL vet
{% if let Some(fidelity) = report.fidelity %}{% if let Some(banner) = fidelity.warning_banner() %}
{{ banner }}
{% endif %}{% endif %}
**Components:** {{ report.component_count }}{% if self.show("coverage") %} | **Files:** {{ report.owned_files }} owned, {{ report.unowned_files }} unowned, {{ report.multi_owned_files }} multi-owned, {{ report.ignored_files }} ignored{% endif %}{% if self.show("cochange") %} | **Git:** {{ super::git_status(report.git) }}{% endif %}{% if !report.focus_components.is_empty() %} | **Focus:** {{ report.focus_components.join(", ") }}{% endif %}
{%- if report.selected_section.is_none() %}
{%- let advisories = self.rows("advisories", report.advisories) %}
{%- for advisory in advisories %}
  [advisory] {{ advisory }}
{%- endfor %}
{%- let hidden = report.advisories.len() - advisories.len() %}
{%- if hidden > 0 %}
_{{ hidden }} more {% if hidden == 1 %}advisory{% else %}advisories{% endif %} in `{{ self.section_command("questions") }}`._
{%- endif %}
{%- endif %}
{%- let clean = self.clean_sections() %}
{%- if !clean.is_empty() %}

Clean: {{ clean.join(", ") }}
{%- endif %}
{%- if self.show("obligations") && (report.obligations.total > 0 || report.selected_section.is_some()) %}

## Obligations ledger ({{ report.obligations.total }})

**Status**{% for (status, count) in report.status_counts %} {{ status }} {{ count }}{% if !loop.last %} ·{% endif %}{% endfor %}
**Precision**{% for (precision, count) in report.precision_counts %} {{ precision }} {{ count }}{% if !loop.last %} ·{% endif %}{% endfor %}
**Omitted**{% for (status, count) in omitted %} {{ status }} {{ count }}{% if !loop.last %} ·{% endif %}{% endfor %}
{%- for row in self.rows("obligations", report.obligations.items) %}
{%- if loop.first %}{{ "\n" }}{% endif %}
{%- if full %}
- `{{ row.entity }}` [{{ row.status }} | {{ row.evidence_precision }}] — {{ row.statement }}
  - Status note: {{ row.status_note }}
  {%- if !row.code_anchors.is_empty() %}
  - Code: {% for c in row.code_anchors %}`{{ c.anchor }}` ({% if !c.resolved %}unresolved{% else if c.non_callable_type %}non-callable type{% else %}resolved{% endif %}{% if let Some(pin) = c.pin_state %}, pin: {{ pin|fmt("{:?}") }}{% endif %}){% if !loop.last %}, {% endif %}{% endfor %}
  {%- else %}
  - Code: none
  {%- endif %}
  {%- if !row.verifiers.is_empty() %}
  - Verifiers: {% for v in row.verifiers %}`{{ v.anchor }}` (`{{ v.verifier_kind }}`{% if !v.resolved %}, unresolved{% endif %}{% if let Some(pin) = v.pin_state %}, pin: {{ pin|fmt("{:?}") }}{% endif %}){% if !loop.last %}, {% endif %}{% endfor %}
  {%- else %}
  - Verifiers: none
  {%- endif %}
  {%- if !row.gaps.is_empty() %}
  - Gaps: {{ row.gaps.join("; ") }}
  {%- endif %}
  {%- if let Some(summary) = row.realizer_summary %}
  - Realizer coverage: {{ summary.covered_operational_realizers }}/{{ summary.total_operational_realizers }} operational realizers covered ({{ summary.unverified_operational_realizers }} unverified, {{ summary.realizers_with_gaps }} with gaps, {{ summary.realizers_with_broken_verifiers }} with broken verifiers{% if summary.component_only_realizers > 0 %}, {{ summary.component_only_realizers }} component-only{% endif %})
  {%- endif %}
  {%- if !row.realizer_evidence.is_empty() %}
  - Realizer evidence:
  {%- for realizer in row.realizer_evidence %}
    - `{{ realizer.entity }}` (`{{ realizer.kind }}`): {% if let Some(status) = realizer.status %}`{{ status }}`{% else %}component-only{% endif %} | precision `{{ realizer.evidence_precision }}` | {{ realizer.verifier_count }} verifier(s), {{ realizer.gap_count }} gap(s), {{ realizer.code_anchors_count }} code anchor(s){% if realizer.has_broken_code %}, broken code{% endif %}{% if realizer.has_broken_verifier %}, broken verifier{% endif %}{% if realizer.is_component_only %}, component-only{% endif %}
  {%- endfor %}
  {%- endif %}
{%- else %}
{{ self::compact_obligation(row) }}
{%- endif %}
{%- endfor %}
{%- if report.selected_section.is_none() %}

_Review evidence with `{{ self.section_command("obligations") }}`._
{%- else %}
{%- if !full && report.obligations.total > 0 %}

_Add `--full` to expand verifier and code anchors._
{%- endif %}
{%- if let Some(command) = report.obligations.next_command %}

_Continue: `{{ command }}{% if full %} --full{% endif %}`_
{%- endif %}
{%- endif %}
{%- endif %}
{%- if report.selected_section.as_deref() == Some("questions") && report.questions.total > 0 %}

## Engineering questions (informational)
{% for row in report.questions.items %}
{{ self::question(row) }}
{%- endfor %}
{{- brief_continuation(report.questions) }}
{%- endif %}
{%- if report.selected_section.as_deref() == Some("gaps") && report.gaps.total > 0 %}

## Declared unverified gaps ({{ report.gaps.total }})
{% for gap in report.gaps.items %}
- `{{ gap.entity }}`{% if gap.partial %} (partial){% endif %}: {{ gap.reason }}
{%- endfor %}
{{- brief_continuation(report.gaps) }}
{%- endif %}
{%- if self.show("surfaces") && (report.surfaces.total > 0 || report.surfaces_unbindable_count > 0) %}

## Public surfaces for review ({{ report.surfaces.total }} {% if report.surfaces.total == 1 %}group{% else %}groups{% endif %}, {{ report.surfaces_candidate_count }} {% if !full && report.surfaces.offset > 0 %}remaining {% endif %}{% if report.surfaces_candidate_count == 1 %}candidate{% else %}candidates{% endif %})
{%- if report.selected_section.is_some() %}
{{- self.surface_details() }}
{%- else %}
{%- for group in self.rows("surfaces", report.surfaces.items) %}
- `{{ group.component }}` / `{{ group.group }}` [api_family] — {{ self::family_preview(group, *full) }}
{%- endfor %}

_Review surfaces with `{{ self.section_command("surfaces") }}`._
{%- endif %}
{%- if report.surfaces_unbindable_count > 0 %}

{{ report.surfaces_unbindable_count }} unbindable declaration(s) omitted from paste-ready candidates.
{%- endif %}
{%- endif %}
{%- if report.selected_section.as_deref() == Some("evidence") && report.evidence.total > 0 %}

## Sole whole-file evidence ({{ report.evidence.total }} {% if report.evidence.total == 1 %}file{% else %}files{% endif %})
{% for row in report.evidence.items %}
### `{{ row.file }}`
{% for claim in row.claims %}
- `{{ claim.entity }}` — {{ claim.statement }}
{%- if let Some(description) = claim.description %}
  - {{ description }}
{%- endif %}
{%- for scope in claim.scope %}
  - Scope: `{{ scope }}`
{%- endfor %}
{%- for assumption in claim.assumes %}
  - Assumes: `{{ assumption }}`
{%- endfor %}
{%- for purpose in claim.purposes %}
  - Claimed purpose: {{ purpose }}
{%- endfor %}
{%- if !claim.when.is_empty() %}
  - When: {{ super::format_config_gates(claim.when) }}
{%- endif %}
{%- for bound in claim.bounds %}
  - {{ super::format_bound_inline(bound, false) }}
{%- endfor %}
{%- for pre in claim.pre %}
  - Requires: {{ pre }}
{%- endfor %}
{%- for post in claim.post %}
  - Ensures: {{ post }}
{%- endfor %}
{%- for (error, detail) in claim.errors %}
  - `{{ error }}`: {{ detail }}
{%- endfor %}
{% endfor %}
{%- endfor %}
{{- brief_continuation(report.evidence) }}
{%- endif %}
{%- if report.empty_spec %}
_Workspace has no declared components yet. Add components and `code` globs in `.ael/system.k`, then re-run `ael vet`._
{% endif %}

{%- if self.show_coverage() && (report.unowned_prefixes.total > 0 || report.multi_owned.total > 0) %}

## Coverage
{%- if !report.unowned_prefixes.items.is_empty() %}

### Unowned files ({{ report.unowned_files }} total)

{%- for row in self.rows("coverage", report.unowned_prefixes.items) %}
- `{{ row.prefix }}` ({{ row.file_count }} {% if row.file_count == 1 %}file{% else %}files{% endif %}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- more(report.unowned_prefixes, "coverage", self.rows("coverage", report.unowned_prefixes.items).len()) }}
{%- endif %}
{%- if !report.multi_owned.items.is_empty() %}

### Multi-owned files ({{ report.multi_owned.total }})
{%- for row in self.rows("multi-owned", report.multi_owned.items) %}
- `{{ row.file }}` → {{ row.components.join(", ") }}
{%- endfor %}
{{- more(report.multi_owned, "multi-owned", self.rows("multi-owned", report.multi_owned.items).len()) }}
{%- endif %}
{%- endif %}

{%- if report.component_count > 0 %}
{%- if report.selected_section.as_deref() == Some("agreements") && report.agreements.total > 0 %}

## Agreements ({{ report.agreements.total }})
{{- edges(report.agreements) }}
{%- endif %}

{%- if self.show("divergences") && report.divergences.total > 0 %}
{%- let rows = self.rows("divergences", divergences) %}
{%- let overlap = report.divergences.items.len() - divergences.len() %}
{%- if !rows.is_empty() %}

## Divergences ({{ report.divergences.total - overlap }})
{%- for row in rows %}
- {{ row.from }} → {{ row.to }} ({{ self::edge_counts(row, *report.has_c_files, true) }}) — {{ row.samples.join(", ") }}
{%- endfor %}
{%- endif %}
{{- more(report.divergences, "divergences", rows.len() + overlap) }}
{%- endif %}

{%- if self.show("absences") && report.absences.total > 0 %}

## Absences ({{ report.absences.total }})
{%- for row in self.rows("absences", report.absences.items) %}
- {{ row.from }} → {{ row.to }}{% if report.has_c_files %} — {{ self::absence_detail(*row.transitive) }}{% endif %}
{%- if let Some(p) = row.purpose %} — {{ p }}{% endif %}
{%- endfor %}
{{- more(report.absences, "absences", self.rows("absences", report.absences.items).len()) }}
{%- endif %}

{%- if self.show("failing-forbids") && report.failing_forbids.total > 0 %}

## Failing `forbids` ({{ report.failing_forbids.total }})
{%- for row in self.rows("failing-forbids", report.failing_forbids.items) %}
- {{ row.from }} → {{ row.to }} ({{ row.violation_count }} violations) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- more(report.failing_forbids, "failing-forbids", self.rows("failing-forbids", report.failing_forbids.items).len()) }}
{%- endif %}

{%- if report.selected_section.as_deref() == Some("one-way") && report.one_way_edges.total > 0 %}

## Neutral one-way edges ({{ report.one_way_edges.total }})
{{- edges(report.one_way_edges) }}
{%- endif %}

{%- if report.selected_section.as_deref() == Some("cochange") && report.git.has_usable_history() %}
{%- if report.cross_boundary_cochange.total > 0 %}

## Cross-boundary Git co-change ({{ report.cross_boundary_cochange.total }})

| File A (`comp`) | File B (`comp`) | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |
{%- for row in report.cross_boundary_cochange.items %}
| `{{ row.file_a }}` (`{{ row.component_a }}`) | `{{ row.file_b }}` (`{{ row.component_b }}`) | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |
{%- endfor %}
{{- pages::continuation(report.cross_boundary_cochange, spaced = true) }}
{%- endif %}
{%- if !report.prod_test_cochange.is_empty() %}

### Co-changed tests per component
{%- for row in report.prod_test_cochange %}
- `{{ row.component }}`: `{{ row.prod_file }}` ↔ `{{ row.test_file }}` ({{ row.shared_commits }} commits, Jaccard {{ row.jaccard }})
{%- endfor %}
{%- endif %}
{%- endif %}

{%- if self.show("cohesion") && report.cohesion.total > 0 %}
{%- if report.selected_section.is_none() %}

{% if !report.cycles.is_empty() %}{{ report.cycles.len() }} import cycle{% if report.cycles.len() != 1 %}s{% endif %}. {% endif %}List metrics with `{{ self.section_command("cohesion") }}`.
{%- else %}

## Component cohesion ({{ report.cohesion.total }})
{%- if !report.cohesion.items.is_empty() %}

| Component | Files | In | Out | Cohesion | Fan-in | Fan-out | Instability | Cycle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
{%- for row in report.cohesion.items %}
| `{{ row.component }}` | {{ row.owned_files }} | {{ row.internal_edges }} | {{ row.external_edges }} | {% if let Some(c) = row.cohesion %}{{ c }}{% else %}—{% endif %} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {{ super::cycle_marker(*row.in_cycle) }} |
{%- endfor %}
{{- pages::continuation(report.cohesion, spaced = true) }}
{%- endif %}
{%- if !report.cycles.is_empty() %}

### Declared-component import cycles
{% for cycle in report.cycles %}
- {{ cycle.components.join(" ↔ ") }} ({{ cycle.crossing_edges }} crossing edges)
{%- endfor %}
{%- endif %}
{%- endif %}
{%- endif %}
{%- endif %}
