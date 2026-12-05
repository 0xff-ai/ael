//! Built-in AEL documentation embedded once and served by the CLI.

use std::str::FromStr;
use std::sync::LazyLock;

use ael_ast::EXCLUDED_DIRS;
use ael_model::PackId;
use strum::VariantArray as _;

use crate::drift::DEFAULT_PRODUCTION_IGNORES;
use crate::error::{EngineError, EngineResult};
use crate::render::code_list;
use crate::ignore::AUTO_IGNORE_DIRS;

const GUIDE_OVERVIEW: &str = include_str!("../guides/overview.md");
const GUIDE_ONBOARDING: &str = include_str!("../guides/onboarding.md");
const GUIDE_AUTHORING: &str = include_str!("../guides/authoring.md");
const GUIDE_WORKFLOW: &str = include_str!("../guides/workflow.md");
/// `ael doc kcl.mod`, rendered on first use from the manifest `ael init` writes and from the
/// built-in ignore lists, so none of them is typed twice.
static GUIDE_KCL_MOD: LazyLock<String> = LazyLock::new(render_kcl_mod_guide);

fn render_kcl_mod_guide() -> String {
    let manifest = ael_kcl::render_manifest(
        "my_service",
        &[PackId::Security],
        &["fixtures/**".to_owned(), "generated/**".to_owned()],
    );
    let excluded_dirs = code_list(EXCLUDED_DIRS.iter().map(|dir| format!("{dir}/")));
    let production_ignores = code_list(DEFAULT_PRODUCTION_IGNORES);
    let auto_ignores = code_list(AUTO_IGNORE_DIRS.iter().map(|dir| format!("{dir}/**")));
    format!(
        r#"# AEL manifest (`.ael/kcl.mod`)

`.ael/kcl.mod` configures the KCL package, generated dependencies, optional packs, and production ignore globs. `ael init` creates it.

```toml
{manifest}```

- `[package]`: KCL package metadata. `ael init` infers `name` from `Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, or the directory name.
- `[dependencies]`: Generated ontology in `.ael/.gen/` (gitignored; materialized by `ael init` and `ael check`).
- `[ael] packs`: Optional packs. `"security"` enables `import packs.security as security` and `security.Bind(...)`. An unknown pack name fails compilation, and the error lists the packs that exist.
- `[ael] ignore`: Repo-relative globs excluded from production ownership (`bind/unowned-file`) and drift indexing.

## Ignored by default

These directories are never indexed, at any depth: {excluded_dirs}.

These globs are left out of production ownership but stay indexed repo-wide for verifier symbols in `impl.Bind.verified_by`: {production_ignores}.

## Globs & barrel files

- Paths are repo-relative with `/` separators and no leading `./` or `/`.
- `*` matches within one path segment (`src/*.rs` is non-recursive); `**` matches any depth. An `owns` glob matching zero files fails `bind/broken-anchor`.
- Put vendored, fixture, or generated directories in `[ael] ignore`. `ael init` adds each of these directories wherever it appears: {auto_ignores}. It also adds TypeScript `.d.ts` files and Vite, Vitest and ESLint config files. Keep pure re-export barrels (`src/lib.rs`, `mod.rs`, `index.ts`, `__init__.py`) and C umbrella headers owned when possible. Ignored pure barrels and headers still route imports for verification. See `ael doc languages` for language-specific routing.
"#
    )
}

/// Typed built-in AEL documentation topics.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[strum(serialize_all = "snake_case")]
pub enum GuideTopic {
    Overview,
    Onboarding,
    Authoring,
    Workflow,
    #[strum(serialize = "kcl.mod")]
    KclMod,
}

impl GuideTopic {
    /// All built-in documentation topics in canonical display order.
    pub const ALL: &'static [Self] = Self::VARIANTS;

    /// Canonical lowercase topic slug (`"overview"`, `"authoring"`, `"workflow"`, `"kcl.mod"`).
    #[must_use]
    pub fn slug(self) -> &'static str {
        self.into()
    }

    /// Resource title: the guide's first `# ` heading, without backticks.
    #[must_use]
    pub fn title(self) -> String {
        self.markdown()
            .lines()
            .find_map(|line| line.strip_prefix("# "))
            .expect("every guide starts with a `# ` heading")
            .replace('`', "")
    }

    /// Short description for `ael doc` index discovery.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Overview => {
                "Why a typed spec, what binding means, the trust model, and what AEL does not prove"
            }
            Self::Onboarding => {
                "Brownfield onboarding: meet-in-the-middle reflexion loop, architectural taste, effect lens, and triangulation"
            }
            Self::Authoring => "How to write `.ael/`: depth by risk (R0-R4), entity sizing, worked slice, and extensions",
            Self::Workflow => "Spec changes, locking, the CI gate, and multi-PR migrations",
            Self::KclMod => "Manifest: dependencies, packs, ignore globs, and barrel files",
        }
    }

    /// Markdown content for this topic.
    #[must_use]
    pub fn markdown(self) -> &'static str {
        match self {
            Self::Overview => GUIDE_OVERVIEW,
            Self::Onboarding => GUIDE_ONBOARDING,
            Self::Authoring => GUIDE_AUTHORING,
            Self::Workflow => GUIDE_WORKFLOW,
            Self::KclMod => GUIDE_KCL_MOD.as_str(),
        }
    }
}

impl FromStr for GuideTopic {
    type Err = EngineError;

    fn from_str(s: &str) -> EngineResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "overview" => Ok(Self::Overview),
            "onboarding" => Ok(Self::Onboarding),
            "authoring" => Ok(Self::Authoring),
            "workflow" => Ok(Self::Workflow),
            "kcl.mod" => Ok(Self::KclMod),
            "schema" => Err(EngineError::InvalidInput(
                "schema docs are live-extracted from KCL; run `ael doc schema`".to_owned(),
            )),
            other => Err(EngineError::InvalidInput(format!(
                "unknown guide topic `{other}` (available: {})",
                Self::ALL
                    .iter()
                    .map(|t| t.slug())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kcl_mod_topic_parses_and_documents_manifest_and_barrels() {
        for spelling in ["kcl.mod", "KCL.MOD"] {
            assert_eq!(
                spelling.parse::<GuideTopic>().expect(spelling),
                GuideTopic::KclMod
            );
        }
        assert_eq!(GuideTopic::KclMod.slug(), "kcl.mod");
        let md = GuideTopic::KclMod.markdown();
        for needle in [
            "[package]",
            "[dependencies]",
            "[ael]",
            "packs",
            "ignore",
            "tests/**",
            "src/lib.rs",
            "mod.rs",
            "index.ts",
            "__init__.py",
        ] {
            assert!(md.contains(needle), "kcl.mod guide missing `{needle}`");
        }
    }

    #[test]
    fn kcl_mod_guide_renders_init_template_and_ignore_lists() {
        let md = GuideTopic::KclMod.markdown();
        let manifest = ael_kcl::render_manifest(
            "my_service",
            &[PackId::Security],
            &["fixtures/**".to_owned(), "generated/**".to_owned()],
        );
        assert!(md.contains(&format!("```toml\n{manifest}```")), "{md}");
        for dir in EXCLUDED_DIRS {
            assert!(md.contains(&format!("`{dir}/`")), "missing `{dir}/`:\n{md}");
        }
        for glob in DEFAULT_PRODUCTION_IGNORES {
            assert!(md.contains(&format!("`{glob}`")), "missing `{glob}`:\n{md}");
        }
        for dir in AUTO_IGNORE_DIRS {
            assert!(
                md.contains(&format!("`{dir}/**`")),
                "missing `{dir}/**`:\n{md}"
            );
        }
    }

    #[test]
    fn kcl_mod_guide_says_an_unknown_pack_fails() {
        let md = GuideTopic::KclMod.markdown();
        assert!(
            md.contains("An unknown pack name fails compilation"),
            "{md}"
        );
    }

    #[test]
    fn kcl_mod_guide_says_init_ignores_fixture_dirs_at_any_depth_and_tool_files() {
        let md = GuideTopic::KclMod.markdown();
        for fact in [
            "adds each of these directories wherever it appears",
            "TypeScript `.d.ts` files and Vite, Vitest and ESLint config files",
        ] {
            assert!(md.contains(fact), "missing `{fact}`:\n{md}");
        }
        assert!(!md.contains("repository root:"), "{md}");
    }

    #[test]
    fn guide_titles_come_from_first_heading() {
        assert_eq!(GuideTopic::Overview.title(), "Overview");
        assert_eq!(GuideTopic::Authoring.title(), "Authoring");
        assert_eq!(GuideTopic::Workflow.title(), "Workflow");
        assert_eq!(GuideTopic::KclMod.title(), "AEL manifest (.ael/kcl.mod)");
    }

    #[test]
    fn removed_guide_aliases_do_not_parse() {
        for alias in [
            "index",
            "brownfield",
            "create",
            "review",
            "kcl_mod",
            "kclmod",
            "manifest",
            "ontology",
        ] {
            assert!(
                alias.parse::<GuideTopic>().is_err(),
                "`{alias}` must not parse as a guide topic"
            );
        }
    }
}
