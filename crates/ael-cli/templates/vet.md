# AEL vet

**Components:** {{ report.component_count }} | **Files:** {{ report.owned_files }} owned, {{ report.unowned_files }} unowned, {{ report.multi_owned_files }} multi-owned, {{ report.ignored_files }} ignored | **Git:** {% if report.git.disabled %}disabled{% else if report.git.git_available %}{% if report.git.shallow %}shallow ({{ report.git.commits_scanned }} commits){% else %}{{ report.git.commits_scanned }} commits{% endif %}{% else %}unavailable{% endif %}{% if !report.focus_components.is_empty() %} | **Focus:** {{ report.focus_components.join(", ") }}{% endif %}
{% if report.selected_section.is_none() && !report.advisories.is_empty() %}
## Modeling advisories
{% for advisory in report.advisories %}
  [advisory] {{ advisory }}{% endfor %}
{% endif %}{% if report.empty_spec %}
_Workspace has no declared components yet. Add components and `owns` globs in `.ael/system.k`, then re-run `ael vet`._
{% endif %}{% if show_coverage %}
## Coverage
{% if report.unowned_prefixes.items.is_empty() && report.multi_owned.items.is_empty() %}
All indexed production files have single-component ownership.
{% else %}{% if !report.unowned_prefixes.items.is_empty() %}
### Unowned files ({{ report.unowned_files }} total)

| Directory prefix | Files | Samples |
| --- | ---: | --- |{% for row in report.unowned_prefixes.items %}
| `{{ row.prefix }}` | {{ row.file_count }} | {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.unowned_prefixes.next_command %}
_Showing {{ report.unowned_prefixes.offset + 1 }}–{{ report.unowned_prefixes.offset + report.unowned_prefixes.items.len() }} of {{ report.unowned_prefixes.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if !report.multi_owned.items.is_empty() %}
### Multi-owned files ({{ report.multi_owned.total }})
{% for row in report.multi_owned.items %}
- `{{ row.file }}` → {{ row.components.join(", ") }}{% endfor %}
{% if let Some(cmd) = report.multi_owned.next_command %}
_Showing {{ report.multi_owned.offset + 1 }}–{{ report.multi_owned.offset + report.multi_owned.items.len() }} of {{ report.multi_owned.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% endif %}{% if show_agreements %}
## Agreements ({{ report.agreements.total }})
{% if report.agreements.items.is_empty() %}
None.
{% else %}
| From | To | Files |{% if report.has_c_files %} Transitive |{% endif %} Samples |
| --- | --- | ---: |{% if report.has_c_files %} ---: |{% endif %} --- |{% for row in report.agreements.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.importing_files }} |{% if report.has_c_files %} {{ row.transitive }} |{% endif %} {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.agreements.next_command %}
_Showing {{ report.agreements.offset + 1 }}–{{ report.agreements.offset + report.agreements.items.len() }} of {{ report.agreements.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_divergences %}
## Divergences ({{ report.divergences.total }})
{% if report.divergences.items.is_empty() %}
None.
{% else %}
| From | To | Files |{% if report.has_c_files %} Transitive |{% endif %} Precision | Samples |
| --- | --- | ---: |{% if report.has_c_files %} ---: |{% endif %} --- | --- |{% for row in report.divergences.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.importing_files }} |{% if report.has_c_files %} {{ row.transitive }} |{% endif %} {{ row.precision }} | {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.divergences.next_command %}
_Showing {{ report.divergences.offset + 1 }}–{{ report.divergences.offset + report.divergences.items.len() }} of {{ report.divergences.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_absences %}
## Absences ({{ report.absences.total }})
{% if report.absences.items.is_empty() %}
None.
{% else %}
| From | To |{% if report.has_c_files %} Transitive |{% endif %} Purpose |
| --- | --- |{% if report.has_c_files %} --- |{% endif %} --- |{% for row in report.absences.items %}
| `{{ row.from }}` | `{{ row.to }}` |{% if report.has_c_files %} {% if row.transitive > 0 %}0 direct, {{ row.transitive }} transitive *(likely umbrella-header mediated)*{% else %}0{% endif %} |{% endif %} {% if let Some(p) = row.purpose %}{{ p }}{% else %}—{% endif %} |{% endfor %}
{% if let Some(cmd) = report.absences.next_command %}
_Showing {{ report.absences.offset + 1 }}–{{ report.absences.offset + report.absences.items.len() }} of {{ report.absences.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_forbids %}
## Failing `forbids` ({{ report.failing_forbids.total }})
{% if report.failing_forbids.items.is_empty() %}
None.
{% else %}
| From | To | Violations | Samples |
| --- | --- | ---: | --- |{% for row in report.failing_forbids.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.violation_count }} | {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.failing_forbids.next_command %}
_Showing {{ report.failing_forbids.offset + 1 }}–{{ report.failing_forbids.offset + report.failing_forbids.items.len() }} of {{ report.failing_forbids.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_one_way %}
## Neutral one-way edges ({{ report.one_way_edges.total }})
{% if report.one_way_edges.items.is_empty() %}
None.
{% else %}
| From | To | Files |{% if report.has_c_files %} Transitive |{% endif %} Samples |
| --- | --- | ---: |{% if report.has_c_files %} ---: |{% endif %} --- |{% for row in report.one_way_edges.items %}
| `{{ row.from }}` | `{{ row.to }}` | {{ row.importing_files }} |{% if report.has_c_files %} {{ row.transitive }} |{% endif %} {{ row.samples.join(", ") }} |{% endfor %}
{% if let Some(cmd) = report.one_way_edges.next_command %}
_Showing {{ report.one_way_edges.offset + 1 }}–{{ report.one_way_edges.offset + report.one_way_edges.items.len() }} of {{ report.one_way_edges.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% endif %}{% if show_cochange %}
## Cross-boundary Git co-change ({{ report.cross_boundary_cochange.total }})
{% if report.cross_boundary_cochange.items.is_empty() %}
None.
{% else %}
| File A (`comp`) | File B (`comp`) | Shared | Jaccard | Direct import |
| --- | --- | ---: | ---: | --- |{% for row in report.cross_boundary_cochange.items %}
| `{{ row.file_a }}` (`{{ row.component_a }}`) | `{{ row.file_b }}` (`{{ row.component_b }}`) | {{ row.shared_commits }} | {{ row.jaccard }} | {{ row.has_import }} |{% endfor %}
{% if let Some(cmd) = report.cross_boundary_cochange.next_command %}
_Showing {{ report.cross_boundary_cochange.offset + 1 }}–{{ report.cross_boundary_cochange.offset + report.cross_boundary_cochange.items.len() }} of {{ report.cross_boundary_cochange.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if !report.prod_test_cochange.is_empty() %}
### Co-changed tests per component
{% for row in report.prod_test_cochange %}
- `{{ row.component }}`: `{{ row.prod_file }}` ↔ `{{ row.test_file }}` ({{ row.shared_commits }} commits, Jaccard {{ row.jaccard }}){% endfor %}
{% endif %}{% endif %}{% if show_cohesion %}
## Component cohesion ({{ report.cohesion.total }})
{% if !report.cohesion.items.is_empty() %}
| Component | Files | In | Out | Cohesion | Fan-in | Fan-out | Instability | Cycle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |{% for row in report.cohesion.items %}
| `{{ row.component }}` | {{ row.owned_files }} | {{ row.internal_edges }} | {{ row.external_edges }} | {% if let Some(c) = row.cohesion %}{{ c }}{% else %}—{% endif %} | {{ row.fan_in }} | {{ row.fan_out }} | {{ row.instability }} | {% if row.in_cycle %}yes{% else %}—{% endif %} |{% endfor %}
{% if let Some(cmd) = report.cohesion.next_command %}
_Showing {{ report.cohesion.offset + 1 }}–{{ report.cohesion.offset + report.cohesion.items.len() }} of {{ report.cohesion.total }}. Continue: `{{ cmd }}`_
{% endif %}{% endif %}{% if !report.cycles.is_empty() %}
### Declared-component import cycles
{% for cycle in report.cycles %}
- {{ cycle.components.join(" ↔ ") }} ({{ cycle.crossing_edges }} crossing edges){% endfor %}
{% endif %}{% endif %}
