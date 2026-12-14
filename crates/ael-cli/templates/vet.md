{% macro continuation(page) -%}
{%- if let Some(cmd) = page.next_command %}
_Showing {{ page.offset + 1 }}–{{ page.offset + page.items.len() }} of {{ page.total }}. Continue: `{{ cmd }}`_
{%- endif %}
{%- endmacro -%}
{% macro brief_continuation(page) %}{% if let Some(cmd) = page.next_command %}
_Continue: `{{ cmd }}`_
{% endif %}{% endmacro -%}
{% macro edges(page, has_c, precision) -%}
{%- if page.items.is_empty() %}
None.
{%- else %}
{%- for row in page.items %}
- {{ row.from }} → {{ row.to }} ({{ row.importing_files }} file{% if row.importing_files != 1 %}s{% endif %}{% if has_c %}, {{ row.transitive }} transitive{% endif %}{% if precision %}, {{ row.precision }}{% endif %}) — {{ row.samples.join(", ") }}
{%- endfor %}
{{- continuation(page) }}
{%- endif %}
{%- endmacro -%}
# AEL vet

**Components:** {{ report.component_count }} | **Files:** {{ report.owned_files }} owned, {{ report.unowned_files }} unowned, {{ report.multi_owned_files }} multi-owned, {{ report.ignored_files }} ignored | **Git:** {% if report.git.disabled %}disabled{% else if report.git.git_available %}{% if report.git.shallow %}shallow ({{ report.git.commits_scanned }} commits){% else %}{{ report.git.commits_scanned }} commits{% endif %}{% else %}unavailable{% endif %}{% if !report.focus_components.is_empty() %} | **Focus:** {{ report.focus_components.join(", ") }}
{% endif %}
{% if report.selected_section.is_none() %}
{% for advisory in report.advisories %}{% if let DepthAdvisory::CatchallComponent { .. } = advisory %}
  [advisory] {{ advisory }}{% endif %}{% endfor %}
{% endif %}{% if self.show("questions") && report.questions.total > 0 %}
## Engineering questions (informational)
{% for row in report.questions.items %}
{{ self::question(row) }}{% endfor %}
{{ brief_continuation(report.questions) }}{% endif %}{% if self.show("gaps") && report.gaps.total > 0 %}
## Declared unverified gaps ({{ report.gaps.total }})
{% for gap in report.gaps.items %}
- `{{ gap.entity }}`{% if gap.partial %} (partial){% endif %}: {{ gap.reason }}{% endfor %}
{{ brief_continuation(report.gaps) }}{% endif %}{% if report.selected_section.as_deref() == Some("evidence") %}
## Sole whole-file evidence ({{ report.evidence.total }} files)
{% for row in report.evidence.items %}
### `{{ row.file }}`
{% for claim in row.claims %}
- `{{ claim.entity }}` — {{ claim.statement }}
{% if let Some(description) = claim.description %}  - {{ description }}
{% endif %}{% for scope in claim.scope %}  - Scope: `{{ scope }}`
{% endfor %}{% for assumption in claim.assumes %}  - Assumes: `{{ assumption }}`
{% endfor %}{% for purpose in claim.purposes %}  - Claimed purpose: {{ purpose }}
{% endfor %}{% if !claim.when.is_empty() %}  - When: {{ super::format_config_gates(claim.when) }}
{% endif %}{% for bound in claim.bounds %}  - {{ super::format_bound_inline(bound,false) }}
{% endfor %}{% for pre in claim.pre %}  - Requires: {{ pre }}
{% endfor %}{% for post in claim.post %}  - Ensures: {{ post }}
{% endfor %}{% for (error,detail) in claim.errors %}  - `{{ error }}`: {{ detail }}
{% endfor %}{% endfor %}{% endfor %}
{{ brief_continuation(report.evidence) }}
{% endif %}{% if report.empty_spec %}
_Workspace has no declared components yet. Add components and `owns` globs in `.ael/system.k`, then re-run `ael vet`._
{% endif %}{% if self.show_coverage() %}
## Coverage
{%- if report.unowned_prefixes.total == 0 && report.multi_owned.total == 0 %}
All indexed production files have single-component ownership.
{% else %}{% if !report.unowned_prefixes.items.is_empty() %}
### Unowned files ({{ report.unowned_files }} total)

{%- for row in report.unowned_prefixes.items %}
- `{{ row.prefix }}` ({{ row.file_count }} files) — {{ row.samples.join(", ") }}{% endfor %}
{{- continuation(report.unowned_prefixes) }}
{% endif %}{% if !report.multi_owned.items.is_empty() %}
### Multi-owned files ({{ report.multi_owned.total }})
{%- for row in report.multi_owned.items %}
- `{{ row.file }}` → {{ row.components.join(", ") }}{% endfor %}
{{- continuation(report.multi_owned) }}
{% endif %}{% endif %}{% endif %}{% if self.show_component_section("agreements") %}
## Agreements ({{ report.agreements.total }})
{%- if report.selected_section.is_none() %}
List matching imports with `ael vet --section agreements`.
{% else %}
{{- edges(report.agreements, report.has_c_files, false) }}
{% endif %}{% endif %}{% if self.show_component_section("divergences") %}
## Divergences ({{ report.divergences.total }})
{{- edges(report.divergences, report.has_c_files, true) }}
{% endif %}{% if self.show_component_section("absences") %}
## Absences ({{ report.absences.total }})
{%- if report.absences.items.is_empty() %}
None.
{% else %}
{%- for row in report.absences.items %}
- {{ row.from }} → {{ row.to }}{% if report.has_c_files %} — {% if row.transitive > 0 %}0 direct, {{ row.transitive }} transitive *(likely umbrella-header mediated)*{% else %}0 direct or transitive{% endif %}{% endif %}{% if let Some(p) = row.purpose %} — {{ p }}{% endif %}{% endfor %}
{{- continuation(report.absences) }}
{% endif %}{% endif %}{% if self.show_component_section("failing-forbids") %}
## Failing `forbids` ({{ report.failing_forbids.total }})
{%- if report.failing_forbids.items.is_empty() %}
None.
{% else %}
{%- for row in report.failing_forbids.items %}
- {{ row.from }} → {{ row.to }} ({{ row.violation_count }} violations) — {{ row.samples.join(", ") }}{% endfor %}
{{- continuation(report.failing_forbids) }}
{% endif %}{% endif %}{% if self.show_component_section("one-way") %}
## Neutral one-way edges ({{ report.one_way_edges.total }})
{{- edges(report.one_way_edges, report.has_c_files, false) }}
{% endif %}{% if self.show_component_section("cochange") && report.git.has_usable_history() %}
## Cross-boundary Git co-change ({{ report.cross_boundary_cochange.total }})
{%- if report.selected_section.is_none() %}
List file pairs with `ael vet --section cochange`.
{% else if report.cross_boundary_cochange.items.is_empty() %}
None.
{% else %}
| File A (`comp`) | File B (`comp`) | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |{%- for row in report.cross_boundary_cochange.items %}
| `{{ row.file_a }}` (`{{ row.component_a }}`) | `{{ row.file_b }}` (`{{ row.component_b }}`) | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |{% endfor %}
{{- continuation(report.cross_boundary_cochange) }}
{% endif %}{% if report.selected_section.is_some() && !report.prod_test_cochange.is_empty() %}
### Co-changed tests per component
{%- for row in report.prod_test_cochange %}
- `{{ row.component }}`: `{{ row.prod_file }}` ↔ `{{ row.test_file }}` ({{ row.shared_commits }} commits, Jaccard {{ row.jaccard }}){% endfor %}
{% endif %}{% endif %}{% if self.show_component_section("cohesion") %}
## Component cohesion ({{ report.cohesion.total }})
{%- if report.selected_section.is_none() %}
List metrics with `ael vet --section cohesion`.
{% else if !report.cohesion.items.is_empty() %}
| Component | Files | In | Out | Cohesion | Fan-in | Fan-out | Instability | Cycle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |{%- for row in report.cohesion.items %}
| `{{ row.component }}` | {{ row.owned_files }} | {{ row.internal_edges }} | {{ row.external_edges }} | {% if let Some(c) = row.cohesion %}{{ c }}{% else %}—{% endif %} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {% if row.in_cycle %}yes{% else %}—{% endif %} |{% endfor %}
{{- continuation(report.cohesion) }}
{% endif %}{% if !report.cycles.is_empty() %}
### Declared-component import cycles
{% for cycle in report.cycles %}
- {{ cycle.components.join(" ↔ ") }} ({{ cycle.crossing_edges }} crossing edges){% endfor %}
{% endif %}{% endif %}
