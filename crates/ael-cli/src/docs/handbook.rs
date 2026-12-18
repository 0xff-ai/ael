use std::fmt::Write as _;

use ael_engine::render::code_list;
use ael_model::{RuleCategory, VariantArray as _};

struct Chapter {
    slug: &'static str,
    aliases: &'static [&'static str],
    markdown: &'static str,
}

const CHAPTERS: &[Chapter] = &[
    Chapter {
        slug: "overview",
        aliases: &[],
        markdown: include_str!("../../../../handbook/overview.md"),
    },
    Chapter {
        slug: "onboarding",
        aliases: &["existing-codebases"],
        markdown: include_str!("../../../../handbook/onboarding.md"),
    },
    Chapter {
        slug: "spec-first",
        aliases: &[],
        markdown: include_str!("../../../../handbook/spec-first.md"),
    },
    Chapter {
        slug: "facets",
        aliases: &[],
        markdown: include_str!("../../../../handbook/facets.md"),
    },
    Chapter {
        slug: "kcl",
        aliases: &[],
        markdown: include_str!("../../../../handbook/kcl.md"),
    },
    Chapter {
        slug: "bindings",
        aliases: &[],
        markdown: include_str!("../../../../handbook/bindings.md"),
    },
    Chapter {
        slug: "authoring",
        aliases: &[],
        markdown: include_str!("../../../../handbook/authoring.md"),
    },
    Chapter {
        slug: "extensions",
        aliases: &[],
        markdown: include_str!("../../../../handbook/extensions.md"),
    },
    Chapter {
        slug: "changes",
        aliases: &[],
        markdown: include_str!("../../../../handbook/changes.md"),
    },
    Chapter {
        slug: "pinning",
        aliases: &[],
        markdown: include_str!("../../../../handbook/pinning.md"),
    },
    Chapter {
        slug: "trust",
        aliases: &[],
        markdown: include_str!("../../../../handbook/trust.md"),
    },
    Chapter {
        slug: "workflow",
        aliases: &[],
        markdown: include_str!("../../../../handbook/workflow.md"),
    },
    Chapter {
        slug: "agents",
        aliases: &[],
        markdown: include_str!("../../../../handbook/agents.md"),
    },
    Chapter {
        slug: "workbench",
        aliases: &[],
        markdown: include_str!("../../../../handbook/workbench.md"),
    },
    Chapter {
        slug: "experiments",
        aliases: &[],
        markdown: include_str!("../../../../handbook/experiments.md"),
    },
];

pub(super) fn chapter(slug: &str) -> Option<&'static str> {
    CHAPTERS
        .iter()
        .find(|c| c.slug == slug || c.aliases.contains(&slug))
        .map(|c| c.markdown)
}

pub(super) fn index() -> String {
    let categories = code_list(RuleCategory::VARIANTS.iter().map(AsRef::<str>::as_ref));
    let mut out = String::from(
        "# AEL documentation (`ael doc`)\n\n## Handbook\n\n\
- **Start here:** `overview`, `onboarding` (`existing-codebases`), `spec-first`\n\
- **The language:** `facets`, `kcl`, `bindings`, `authoring`, `extensions`, `changes`\n\
- **Packs & languages:** `packs` (`packs/<id>`), `languages` (`languages/<lang>`)\n\
- **The engine:** `pinning`, `trust`, `workflow`, `agents`, `workbench`, `experiments`\n\n\
## Reference\n\n",
    );
    writeln!(
        out,
        "- `schema`: KCL schemas in `ael`, `ael.ref`, `ael.impl`, `ael.change`, and `packs.security` (`--full` for tables)\n\
- `rules`: severity and waivability by rule (`--full` for guidance). Categories include {categories}\n\
- `languages`: file extensions, label comments, and import routing (`ael doc languages <lang>` for one language)\n\
- `packs`: opt-in domain packs (`ael doc packs <id>` for one pack)\n\
- `commands`: usage and options for every command\n\
- `kcl.mod`: manifest dependencies, packs, ignore globs, and barrel files\n\n\
Run `ael skill list` to find agent workflows. Try `ael doc authoring`, `ael doc Component impl.Bind kcl.mod`, or `ael doc arch/forbidden-dep`."
    )
    .unwrap();
    out
}
