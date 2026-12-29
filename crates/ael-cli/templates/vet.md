{% import "pagination.md" as pages -%}
{% import "rules.md" as facts -%}
{% macro brief_continuation(page) -%}
{%- if let Some(cmd) = page.next_command %}

_Continue: `{{ cmd }}`_
{%- endif -%}
{%- endmacro -%}
{% macro edges(page, has_c, precision) -%}
{%- for row in page.items %}
- {{ row.from }} → {{ row.to }} ({{ self::edge_counts(row, *has_c, *precision) }}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- pages::continuation(page) }}
{%- endmacro -%}
{% if !findings_only -%}
# AEL vet

**Components:** {{ report.component_count }} | **Files:** {{ report.owned_files }} owned, {{ report.unowned_files }} unowned, {{ report.multi_owned_files }} multi-owned, {{ report.ignored_files }} ignored | **Git:** {{ super::git_status(report.git) }}{% if !report.focus_components.is_empty() %} | **Focus:** {{ report.focus_components.join(", ") }}{% endif %}
{%- let clean = self.clean_sections() %}
{%- if !clean.is_empty() %}

Clean: {{ clean.join(", ") }}
{%- endif %}
{%- if let Some(notice) = self.past_end_notice() %}

{{ notice }}
{%- endif %}
{%- endif %}
{%- if report.selected_section.is_none() %}
{%- if !report.advisories.is_empty() || !report.binding_advisories.is_empty() %}
{% for advisory in report.advisories %}
  [advisory] {{ advisory }}
{%- endfor %}
{%- for advisory in report.binding_advisories %}
{%- match advisory %}
{%- when BindingAdvisory::NonPublicCode { entity, file, symbol } %}
- [vet/non-public-code] `{{ entity }}` binds non-public `{{ file }}#{{ symbol }}`. A rename will fail `ael check`. Keep this binding only if it marks the component boundary.
{%- when BindingAdvisory::WholeFileTests { entity, file } %}
- [vet/whole-file-tests] `{{ entity }}` verifies with all of `{{ file }}`. Bind the indexed tests by name.
{%- endmatch %}
{%- endfor %}
{%- endif %}
{%- endif %}
{%- let questions = self.questions() %}
{%- if self.show("questions") && (!questions.is_empty() || report.questions.next_command.is_some()) %}

## Engineering questions (informational)
{% for row in questions %}
{{ self::question(row) }}
{%- endfor %}
{{- brief_continuation(report.questions) }}
{%- endif %}
{%- if self.show("gaps") && report.gaps.total > 0 && !report.gaps.items.is_empty() %}

## Declared unverified gaps ({{ report.gaps.total }})
{% for gap in report.gaps.items %}
- `{{ gap.entity }}`{% if gap.partial %} (partial){% endif %}: {{ gap.reason }}
{%- endfor %}
{{- brief_continuation(report.gaps) }}
{%- endif %}
{%- if report.selected_section.as_deref() == Some("evidence") && !report.evidence.items.is_empty() %}

## Sole whole-file evidence ({{ report.evidence.total|plural("file", "files") }})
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
{{- facts::holds_in(claim.holds_in) }}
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
{%- if !findings_only && report.empty_spec %}
_Workspace has no declared components yet. Add components and `code` globs in `.ael/system.k`, then re-run `ael vet`._
{% endif %}

{%- if self.show_coverage() && (report.unowned_prefixes.total > 0 || report.multi_owned.total > 0) %}

## Coverage
{%- if !report.unowned_prefixes.items.is_empty() %}

### Unowned files ({{ report.unowned_files }} total)

{%- for row in report.unowned_prefixes.items %}
- `{{ row.prefix }}` ({{ row.file_count|plural("file", "files") }}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- pages::continuation(report.unowned_prefixes) }}
{% endif %}
{%- if !report.multi_owned.items.is_empty() %}
### Multi-owned files ({{ report.multi_owned.total }})
{%- for row in report.multi_owned.items %}
- `{{ row.file }}` → {{ row.components.join(", ") }}
{%- endfor %}
{{- pages::continuation(report.multi_owned) }}
{% endif %}
{%- endif %}

{%- if report.component_count > 0 %}
{%- if self.show("agreements") && report.agreements.total > 0 && (report.selected_section.is_none() || !report.agreements.items.is_empty()) %}

## Agreements ({{ report.agreements.total }})
{%- if report.selected_section.is_none() %}
List matching imports with `{{ self.section_command("agreements") }}`.
{%- else %}
{{- edges(report.agreements, report.has_c_files, false) }}
{%- endif %}
{%- endif %}

{%- if self.show("divergences") && !report.divergences.items.is_empty() %}

## Divergences ({{ report.divergences.total }})
{{- edges(report.divergences, report.has_c_files, true) }}
{%- endif %}

{%- if self.show("absences") && !report.absences.items.is_empty() %}

## Absences ({{ report.absences.total }})
{%- for row in report.absences.items %}
- {{ row.from }} → {{ row.to }}{% if report.has_c_files %} — {{ self::absence_detail(*row.transitive) }}{% endif %}
{%- if let Some(p) = row.purpose %} — {{ p }}{% endif %}
{%- endfor %}
{{- pages::continuation(report.absences) }}
{%- endif %}

{%- if self.show("failing-forbids") && !report.failing_forbids.items.is_empty() %}

## Failing `forbids` ({{ report.failing_forbids.total }})
{%- for row in report.failing_forbids.items %}
- {{ row.from }} → {{ row.to }} ({{ row.violation_count|plural("violation", "violations") }}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- pages::continuation(report.failing_forbids) }}
{%- endif %}

{%- if self.show("one-way") && !report.one_way_edges.items.is_empty() %}

## Neutral one-way edges ({{ report.one_way_edges.total }})
{{- edges(report.one_way_edges, report.has_c_files, false) }}
{%- endif %}

{%- if self.show("cochange") && report.git.has_usable_history() %}
{%- if report.cross_boundary_cochange.total > 0 && (report.selected_section.is_none() || !report.cross_boundary_cochange.items.is_empty()) %}

## Cross-boundary Git co-change ({{ report.cross_boundary_cochange.total }})
{%- if report.selected_section.is_none() %}
List file pairs with `{{ self.section_command("cochange") }}`.
{%- else %}

| File A (`comp`) | File B (`comp`) | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |
{%- for row in report.cross_boundary_cochange.items %}
| `{{ row.file_a }}` (`{{ row.component_a }}`) | `{{ row.file_b }}` (`{{ row.component_b }}`) | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |
{%- endfor %}
{{- pages::continuation(report.cross_boundary_cochange, spaced = true) }}
{%- endif %}
{%- endif %}
{%- if report.selected_section.is_some() && !report.prod_test_cochange.is_empty() %}

### Co-changed tests per component
{%- for row in report.prod_test_cochange %}
- `{{ row.component }}`: `{{ row.prod_file }}` ↔ `{{ row.test_file }}` ({{ row.shared_commits|plural("commit", "commits") }}, Jaccard {{ row.jaccard }})
{%- endfor %}
{%- endif %}
{%- endif %}

{%- if self.show("cohesion") && report.cohesion.total > 0 && (report.selected_section.is_none() || !report.cohesion.items.is_empty()) %}

## Component cohesion ({{ report.cohesion.total }})
{%- if report.selected_section.is_none() %}
List metrics with `{{ self.section_command("cohesion") }}`.
{%- else if !report.cohesion.items.is_empty() %}

| Component | Files | In | Out | Cohesion | Fan-in | Fan-out | Instability | Cycle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
{%- for row in report.cohesion.items %}
| `{{ row.component }}` | {{ row.owned_files }} | {{ row.internal_edges }} | {{ row.external_edges }} | {% if let Some(c) = row.cohesion %}{{ c }}{% else %}—{% endif %} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {{ super::cycle_marker(*row.in_cycle) }} |
{%- endfor %}
{{- pages::continuation(report.cohesion, spaced = true) }}
{%- endif %}
{%- endif %}
{%- if (findings_only || self.show("cohesion")) && !report.cycles.is_empty() %}

### Declared-component import cycles
{% for cycle in report.cycles %}
- {{ cycle.components.join(" ↔ ") }} ({{ cycle.crossing_edges|plural("crossing edge", "crossing edges") }})
{%- endfor %}
{%- endif %}
{%- endif %}
