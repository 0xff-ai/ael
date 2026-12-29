//! Language-blind import and external-package evidence values.

use std::any::Any;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use smol_str::SmolStr;

use crate::core::id::LanguageId;
use crate::model::{ByteSpan, ImportMention};
use crate::resolve::LookupMode;

/// Private language-owned import payload attached to [`ImportRef`] when a language needs
/// AST-specific clause metadata beyond `specifier` and `named_symbols`.
pub trait ImportData: Any + Send + Sync + fmt::Debug {
    /// Deterministic canonical key used for value equality, ordering, and hashing.
    fn sort_key(&self) -> &str;

    /// Optional custom symbol-mention precision override (otherwise falls back to `PRECISE_MENTION` + `named_symbols`).
    fn mentions(&self, _name: &str) -> Option<ImportMention> {
        None
    }

    fn probe_candidates(&self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportFlags(u8);

impl ImportFlags {
    pub const EMPTY: Self = Self(0);
    /// Scoped or inline import inside a function/block rather than module top-level.
    pub const INLINE: Self = Self(1 << 0);
    /// Transitive textual include (`#include`) excluded from direct dependency edges when forwarded.
    pub const TRANSITIVE_INCLUDE: Self = Self(1 << 1);
    pub const EXPLICIT_TYPE_DECL: Self = Self(1 << 2);
    /// `named_symbols` enumerates an exact closed symbol set (`ImportMention.precise = true`).
    pub const PRECISE_MENTION: Self = Self(1 << 3);
    /// Named imports are computed dynamically at resolution time (`Language::import_names`).
    pub const DYNAMIC_NAMES: Self = Self(1 << 4);
    /// Relative local request whose unresolved target may depend on unindexed probes.
    pub const RELATIVE: Self = Self(1 << 5);
    /// Import sits inside a proven static type-checking guard (e.g. Python `if TYPE_CHECKING:`).
    pub const PROVEN_TYPING_GUARD: Self = Self(1 << 6);
    /// Module request written in a type position (TypeScript `typeof import("x")` and
    /// `import("x").T`), which has no counterpart in the emitted program.
    pub const TYPE_POSITION: Self = Self(1 << 7);
    /// Forms that are certain to be absent from the running program. Each one is decided by
    /// syntax alone, so the set does not depend on what the target declares.
    const ERASED: Self = Self::EXPLICIT_TYPE_DECL
        .union(Self::PROVEN_TYPING_GUARD)
        .union(Self::TYPE_POSITION);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[must_use]
pub struct ImportRef {
    pub language: LanguageId,
    pub mode: LookupMode,
    pub specifier: SmolStr,
    pub display_module: Option<SmolStr>,
    pub named_module: Option<SmolStr>,
    pub flags: ImportFlags,
    pub named_symbols: Arc<[SmolStr]>,
    /// A shared header with no symbol of its own attributes its uses to members in this range.
    pub member_scope: Option<ByteSpan>,
    data: Option<Arc<dyn ImportData>>,
}

impl ImportRef {
    pub fn language_id(&self) -> LanguageId {
        self.language
    }

    /// Whether the import is certain to be erased before the program runs, so that it cannot
    /// form a runtime dependency on its target.
    ///
    /// Unlike [`TypeOnlyOrigin`](crate::TypeOnlyOrigin), this does not depend on resolution:
    /// `import type { SomeClass }` is erased although its target is a value. An inline
    /// `import { type T }` is not erased, because the module may still be loaded for its side
    /// effects (`verbatimModuleSyntax` emits `import {} from "x"`).
    pub fn is_erased(&self) -> bool {
        self.flags.intersects(ImportFlags::ERASED)
    }

    pub fn simple(language: LanguageId, specifier: impl Into<SmolStr>) -> Self {
        Self {
            language,
            specifier: specifier.into(),
            mode: LookupMode::Value,
            display_module: None,
            named_module: None,
            flags: ImportFlags::EMPTY,
            named_symbols: Arc::default(),
            member_scope: None,
            data: None,
        }
    }

    pub fn with_mode(self, mode: LookupMode) -> Self {
        Self { mode, ..self }
    }

    pub fn with_flags(mut self, flags: ImportFlags) -> Self {
        self.flags = self.flags.union(flags);
        self
    }

    pub fn with_display_module(mut self, display: impl Into<SmolStr>) -> Self {
        self.display_module = Some(display.into());
        self
    }

    pub fn with_named_module(mut self, module: impl Into<SmolStr>) -> Self {
        self.named_module = Some(module.into());
        self
    }

    pub fn with_named_symbols<I, S>(mut self, symbols: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SmolStr>,
    {
        self.named_symbols = symbols.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_data<D: ImportData>(mut self, data: D) -> Self {
        self.data = Some(Arc::new(data));
        self
    }

    pub fn data<D: ImportData>(&self) -> Option<&D> {
        (self.data.as_deref()? as &dyn Any).downcast_ref()
    }

    pub fn mentions(&self, name: &str) -> ImportMention {
        if let Some(custom) = self.data.as_deref().and_then(|d| d.mentions(name)) {
            return custom;
        }
        let precise = self.flags.contains(ImportFlags::PRECISE_MENTION);
        ImportMention {
            matches: !precise || self.named_symbols.iter().any(|symbol| symbol == name),
            precise,
        }
    }

    pub fn probe_candidates(&self) -> Vec<String> {
        self.data
            .as_deref()
            .map_or_else(Vec::new, ImportData::probe_candidates)
    }
}

// Payload identity is language-defined. Matcher addresses never contribute to identity.
macro_rules! value_by_key {
    ($ty:ty) => {
        impl PartialEq for $ty {
            fn eq(&self, other: &Self) -> bool {
                self.sort_key() == other.sort_key()
            }
        }

        impl Eq for $ty {}

        impl PartialOrd for $ty {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $ty {
            fn cmp(&self, other: &Self) -> Ordering {
                self.sort_key().cmp(&other.sort_key())
            }
        }

        impl Hash for $ty {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.sort_key().hash(state);
            }
        }
    };
}
value_by_key!(dyn ImportData);

pub type ExternalMatchFn = fn(&ExternalImport, declared: &str) -> bool;

#[derive(Clone)]
#[must_use]
pub struct ExternalImport {
    pub language: LanguageId,
    pub specifier: SmolStr,
    pub resolved_package: Option<SmolStr>,
    pub member: Option<SmolStr>,
    matcher: ExternalMatchFn,
}

impl ExternalImport {
    pub fn new(
        language: LanguageId,
        specifier: impl Into<SmolStr>,
        matcher: ExternalMatchFn,
    ) -> Self {
        Self {
            language,
            specifier: specifier.into(),
            matcher,
            resolved_package: None,
            member: None,
        }
    }

    pub fn slash(language: LanguageId, specifier: impl Into<SmolStr>) -> Self {
        Self::new(language, specifier, |ext, name| {
            crate::paths::slash_prefix_matches(ext.specifier(), name)
        })
    }

    pub fn with_resolved_package(mut self, pkg: Option<SmolStr>) -> Self {
        self.resolved_package = pkg;
        self
    }

    pub fn with_member(self, member: Option<SmolStr>) -> Self {
        Self { member, ..self }
    }

    pub fn specifier(&self) -> &str {
        self.specifier.as_str()
    }

    pub fn resolved_package(&self) -> Option<&str> {
        self.resolved_package.as_deref()
    }

    pub fn member(&self) -> Option<&str> {
        self.member.as_deref()
    }

    pub fn matches_declared(&self, declared: &str) -> bool {
        (self.matcher)(self, declared)
    }

    fn sort_key(&self) -> (LanguageId, &str, Option<&str>, Option<&str>) {
        (
            self.language,
            self.specifier.as_str(),
            self.resolved_package.as_deref(),
            self.member.as_deref(),
        )
    }
}

impl fmt::Debug for ExternalImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalImport")
            .field("language", &self.language)
            .field("specifier", &self.specifier)
            .field("resolved_package", &self.resolved_package)
            .field("member", &self.member)
            .finish()
    }
}

value_by_key!(ExternalImport);
