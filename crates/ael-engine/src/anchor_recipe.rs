use std::collections::BTreeSet;
use std::path::Path;

use ael_ast::{LanguageId, SymbolIndex, SymbolSpan};
use ael_model::SymbolRef;
use serde_json::Value;

use crate::bound::AnchorResolution;

#[derive(Clone, Copy)]
pub(crate) enum AnchorScope<'a> {
    Code(&'a BTreeSet<String>),
    Verification,
}

impl AnchorScope<'_> {
    fn resolve<'a>(
        self,
        index: &'a SymbolIndex,
        reference: &SymbolRef,
    ) -> (AnchorResolution<'a>, Vec<&'a SymbolSpan>) {
        match self {
            Self::Code(files) => AnchorResolution::resolve_scoped_ref(index, files, reference),
            Self::Verification => AnchorResolution::resolve_verification(index, reference),
        }
    }

    fn recipe(self, index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
        let is_c = LanguageId::from_path(Path::new(span.file.as_str())) == Some(LanguageId::C);
        let bare = SymbolRef::new(&span.name);
        if !is_c
            && let (AnchorResolution::Unique(found), matches) = self.resolve(index, &bare)
            && matches.len() == 1
            && std::ptr::eq(found, span)
        {
            return Some(format!("impl.symbol({})", quoted(&span.name)));
        }

        for name in [&span.name, &span.qualified] {
            let scoped = SymbolRef::in_file(name, span.file.as_str());
            if let (AnchorResolution::Unique(found), _) = self.resolve(index, &scoped)
                && std::ptr::eq(found, span)
            {
                return Some(format!(
                    "impl.symbol({}, file={})",
                    quoted(name),
                    quoted(span.file.as_str())
                ));
            }
        }
        None
    }

    pub(crate) fn near_symbols(self, index: &SymbolIndex, missing: &SymbolRef) -> Vec<String> {
        match self {
            Self::Code(files) => self.rank_symbols(
                index,
                missing,
                files.iter().flat_map(|file| index.file(file)),
            ),
            Self::Verification => self.rank_symbols(
                index,
                missing,
                index
                    .verification_files()
                    .flat_map(|file| index.file_verification_spans(file)),
            ),
        }
    }

    pub(crate) fn near_files(self, index: &SymbolIndex, missing: &str) -> Vec<String> {
        match self {
            Self::Code(files) => near_files(missing, files.iter().map(String::as_str)),
            Self::Verification => near_files(missing, index.verification_files()),
        }
    }

    fn rank_symbols<'a>(
        self,
        index: &SymbolIndex,
        missing: &SymbolRef,
        spans: impl IntoIterator<Item = &'a SymbolSpan>,
    ) -> Vec<String> {
        let name = missing.name.rsplit([':', '.']).next().expect("symbol name");
        let declarations = spans.into_iter().filter(|span| span.as_decl().is_some());
        rank_recipes(
            name,
            declarations.map(|span| (span.name.as_str(), span)),
            |span| {
                let other_file = missing.file.as_deref() != Some(span.file.as_str());
                self.recipe(index, span).map(|recipe| (other_file, recipe))
            },
        )
    }
}

fn near_files<'a>(missing: &str, paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    rank_recipes(
        missing,
        paths.into_iter().map(|path| (path, path)),
        |path| Some((false, file_recipe(path))),
    )
}

pub(crate) fn near_labels(
    index: &SymbolIndex,
    files: &BTreeSet<String>,
    missing: &str,
) -> Vec<String> {
    let labels = files.iter().flat_map(|file| index.file_labels(file));
    rank_recipes(
        missing,
        labels.map(|label| (label.tag.as_str(), label.tag.as_str())),
        |tag| Some((false, format!("impl.label({})", quoted(tag)))),
    )
}

fn rank_recipes<'a, T>(
    missing: &str,
    candidates: impl IntoIterator<Item = (&'a str, T)>,
    recipe: impl Fn(T) -> Option<(bool, String)>,
) -> Vec<String> {
    let length = missing.chars().count();
    let max_distance = (length / 3 + 1).min(3);
    let mut closest = BTreeSet::new();
    for (name, value) in candidates {
        if length.abs_diff(name.chars().count()) > max_distance {
            continue;
        }
        let distance = strsim::osa_distance(missing, name);
        if distance <= max_distance
            && let Some((other_file, recipe)) = recipe(value)
        {
            closest.insert((distance, other_file, recipe));
            if closest.len() > 2 {
                closest.pop_last();
            }
        }
    }
    closest.into_iter().map(|(_, _, recipe)| recipe).collect()
}

pub(crate) fn recipe_guidance(candidates: &[String]) -> String {
    let Some(first) = candidates.first() else {
        return String::new();
    };
    format!("\n    near: {}\n    fix: {first}", candidates.join(", "))
}

pub(crate) fn render_scan(
    index: &SymbolIndex,
    file: &str,
    name: Option<&str>,
    owners: &[String],
) -> String {
    let owner = if owners.is_empty() {
        "unavailable".to_owned()
    } else {
        owners.join(", ")
    };
    let mut out = format!("owner: {owner}\n");
    if LanguageId::from_path(Path::new(file)).is_none() {
        out.push_str(&format!("{}  # non-AST file\n", file_recipe(file)));
        return out;
    }

    let all_files = BTreeSet::new(); // An empty code scope resolves bare names repo-wide.
    let (scope, spans) = if index.contains_file(file) {
        (AnchorScope::Code(&all_files), index.file(file))
    } else {
        (
            AnchorScope::Verification,
            index.file_verification_spans(file),
        )
    };
    let mut recipes = BTreeSet::new();
    let mut matched = false;
    for span in spans.iter().filter(|span| span.as_decl().is_some()) {
        if name.is_none_or(|name| span.qualified.contains(name)) {
            matched = true;
            if let Some(recipe) = scope.recipe(index, span) {
                recipes.insert(recipe);
            }
        }
    }
    if recipes.is_empty() {
        let reason = if matched {
            "indexed matches are ambiguous"
        } else {
            "no matching indexed declaration"
        };
        out.push_str(&format!("# {reason}\n"));
    } else {
        for recipe in recipes {
            out.push_str(&recipe);
            out.push('\n');
        }
    }
    out
}

pub(crate) fn file_recipe(path: &str) -> String {
    format!("impl.file({})", quoted(path))
}

fn quoted(value: &str) -> Value {
    Value::String(value.to_owned())
}
