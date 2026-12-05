{%- if !compile_errors.is_empty() -%}
> **Warning:** `.ael/` has {{ compile_errors.len() }} compile error(s); output reflects healthy directories only. Run `ael check` for details.

{% endif -%}
