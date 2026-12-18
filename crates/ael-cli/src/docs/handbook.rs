use std::fmt::Write as _;

use ael_engine::render::code_list;
use ael_model::{RuleCategory, VariantArray as _};

struct Chapter {
    slug: &'static str,
    summary: &'static str,
    markdown: &'static str,
}

impl Chapter {
    fn title(&self) -> &str {
        self.markdown
            .lines()
            .find_map(|line| line.strip_prefix("# "))
            .expect("every handbook chapter has a title")
    }
}

const CHAPTERS: &[Chapter] = &[
    Chapter {
        slug: "overview",
        summary: "Typed specs, bindings, and the limits of verification",
        markdown: include_str!("../../../../handbook/overview.md"),
    },
    Chapter {
        slug: "facets",
        summary: "Intent, architecture, behavior, and reasoning, and the 13 core kinds",
        markdown: include_str!("../../../../handbook/facets.md"),
    },
    Chapter {
        slug: "onboarding",
        summary: "Map an existing codebase and check the design against the code",
        markdown: include_str!("../../../../handbook/onboarding.md"),
    },
    Chapter {
        slug: "authoring",
        summary: "Choose modeling depth, write a spec, and extend the schema",
        markdown: include_str!("../../../../handbook/authoring.md"),
    },
    Chapter {
        slug: "workflow",
        summary: "Review changes, update the pins, set up CI, and plan migrations",
        markdown: include_str!("../../../../handbook/workflow.md"),
    },
    Chapter {
        slug: "agents",
        summary: "Agent skills, lifecycle hooks, and read-only spec enforcement",
        markdown: include_str!("../../../../handbook/agents.md"),
    },
];

pub(super) fn chapter(slug: &str) -> Option<&'static str> {
    CHAPTERS.iter().find(|c| c.slug == slug).map(|c| c.markdown)
}

pub(super) fn index() -> String {
    let mut out = String::from("# AEL documentation (`ael doc`)\n\n## Handbook\n\n");
    for chapter in CHAPTERS {
        writeln!(
            out,
            "- `{}` — **{}**. {}",
            chapter.slug,
            chapter.title(),
            chapter.summary
        )
        .unwrap();
    }
    let categories = code_list(RuleCategory::VARIANTS.iter().map(AsRef::<str>::as_ref));
    writeln!(out, "
## Reference

- `schema` — KCL schemas in `ael`, `ael.ref`, `ael.impl`, `ael.change`, and `packs.security` (`--full` for tables)
- `rules` — severity and waivability by rule (`--full` for guidance). Categories include {categories}
- `languages` — file extensions, label comments, and import routing
- `commands` — usage and options for every command
- `kcl.mod` — manifest dependencies, packs, ignore globs, and barrel files

Run `ael skill list` to find agent workflows. Try `ael doc authoring`, `ael doc Component impl.Bind kcl.mod`, or `ael doc arch/forbidden-dep`.").unwrap();
    out
}
