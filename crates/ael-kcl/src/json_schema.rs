//! Lossless KCL → JSON Schema emitter.
//!
//! `schema/ael/**/*.k`, `schema/packs/**/*.k`, and repo-local `.ael/ext/**/*.k` are the single
//! source of truth for AEL's ontology. This module reads those modules with `kcl-parser` and emits
//! JSON Schema that preserves every piece of structure the Rust domain model needs:
//!
//! - string-literal unions stay literal (`"p0" | "p1"` → `{"type": "string", "enum": [...]}`),
//! - single literals stay exact (`kind = "requirement"` → `{"const": "requirement"}`),
//! - named `type Foo = ...` aliases become named entries in `$defs` / `definitions`,
//! - inheritance is flattened into one object per schema, with base fields keeping their position,
//! - `?` optionality drives `required`, and plain KCL defaults drive `default`,
//! - KCL docstrings and field comments become `description`.
//!
//! Two dialects are produced: Draft 2020-12 for the Workbench and `Graph.pack_schemas`, and
//! Draft-07 as the input of the `typify`-driven Rust code generation in `ael-model`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_model::PackId;
use anyhow::{Context as _, Result, bail};
use kcl_ast::ast::{BasicType, Expr, Identifier, LiteralType, Stmt, Type};
use kcl_parser::parse_file_force_errors;
use serde_json::{Map, Value, json};
use walkdir::WalkDir;

use crate::codegen::{ONTOLOGY_FILES, PACK_FILES};
use crate::discovery::SchemaHierarchy;
use crate::schema_doc::{extract_item_comment, extract_leading_comment};

/// JSON Schema dialect emitted by [`extract_ontology_json_schema`].
///
/// `Draft2020_12` uses `$defs` / `#/$defs/<Name>` and carries `x-ael-*` Workbench annotations.
/// `Draft07` uses `definitions` / `#/definitions/<Name>` and is the input format of
/// `typify`/`schemars 0.8`, which generates `ael-model`'s Rust ontology types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonSchemaDialect {
    /// Draft 2020-12 (`$defs`, `#/$defs/<Name>`) for runtime `Graph.pack_schemas` and the Workbench.
    Draft2020_12,
    /// Draft-07 (`definitions`, `#/definitions/<Name>`) for `typify 0.11.0` (`schemars 0.8`).
    Draft07,
}

impl JsonSchemaDialect {
    /// Canonical `$schema` URI for this dialect.
    #[must_use]
    pub const fn schema_uri(self) -> &'static str {
        match self {
            Self::Draft2020_12 => "https://json-schema.org/draft/2020-12/schema",
            Self::Draft07 => "http://json-schema.org/draft-07/schema#",
        }
    }

    /// Key holding named definitions in this dialect.
    const fn defs_key(self) -> &'static str {
        match self {
            Self::Draft2020_12 => "$defs",
            Self::Draft07 => "definitions",
        }
    }

    /// Local `$ref` URI pointing at definition `name`.
    fn ref_uri(self, name: &str) -> String {
        format!("#/{}/{name}", self.defs_key())
    }

    /// True for the dialect that carries Workbench (`x-ael-*`) annotations.
    const fn is_workbench(self) -> bool {
        matches!(self, Self::Draft2020_12)
    }
}

/// One KCL source file participating in a schema extraction.
#[derive(Debug, Clone)]
struct SourceFile {
    /// Dotted, unique module name (`ael.base`, `work.work`, `ext.work`).
    module: String,
    /// Prefix of KCL-qualified schema names declared by this module (`ael`, `work`, `ext`).
    key_prefix: String,
    /// Package the module belongs to (`ael`, `packs.work`, `ext`); siblings share package scope.
    package: String,
    /// Path, used in error messages.
    path: String,
    /// Source text of the module.
    source: String,
    /// Built-in pack owning the module, if any.
    pack: Option<PackId>,
    /// True when this module's schemas are exported as top-level pack schemas.
    export: bool,
}

impl SourceFile {
    fn new(
        module: String,
        key_prefix: String,
        package: String,
        path: String,
        source: String,
    ) -> Self {
        Self {
            module,
            key_prefix,
            package,
            path,
            source,
            pack: None,
            export: false,
        }
    }

    fn with_pack(mut self, pack: Option<PackId>) -> Self {
        self.pack = pack;
        self
    }

    fn exported(mut self) -> Self {
        self.export = true;
        self
    }
}

/// A `type Foo = ...` alias declaration.
#[derive(Debug, Clone)]
struct AliasEntry {
    ty: Type,
    doc: Option<String>,
}

/// One field declared inside a `schema` body.
#[derive(Debug, Clone)]
struct FieldEntry {
    name: String,
    /// `None` for a plain `name = expr` assignment whose type comes from the parent schema.
    ty: Option<Type>,
    optional: bool,
    doc: Option<String>,
    default: Option<Value>,
}

/// A parsed `schema` declaration.
#[derive(Debug, Clone)]
struct SchemaEntry {
    name: String,
    module: String,
    key_prefix: String,
    parent: Option<Identifier>,
    doc: Option<String>,
    fields: Vec<FieldEntry>,
}

/// One parsed module plus its import and declaration indexes.
#[derive(Debug, Clone)]
struct ModuleEntry {
    file: SourceFile,
    imports: BTreeMap<String, String>,
    aliases: BTreeMap<String, AliasEntry>,
    schemas: BTreeMap<String, SchemaEntry>,
}

/// Index over every module of an extraction, with KCL-style name resolution.
#[derive(Debug, Default)]
struct Registry {
    modules: BTreeMap<String, ModuleEntry>,
    packages: BTreeMap<String, BTreeSet<String>>,
    pkgpaths: BTreeMap<String, String>,
}

/// Where a KCL type name resolved to.
#[derive(Debug, Clone)]
enum Resolution {
    Schema { module: String, name: String },
    Alias { module: String, name: String },
}

impl Resolution {
    fn leaf(&self) -> &str {
        match self {
            Self::Schema { name, .. } | Self::Alias { name, .. } => name,
        }
    }

    fn module(&self) -> &str {
        match self {
            Self::Schema { module, .. } | Self::Alias { module, .. } => module,
        }
    }
}

impl Registry {
    fn build(files: &[SourceFile]) -> Result<Self> {
        let mut registry = Self::default();
        for file in files {
            let ast = parse_file_force_errors(&file.path, Some(file.source.clone()))
                .with_context(|| format!("parse {} as KCL", file.path))?;
            let mut entry = ModuleEntry {
                file: file.clone(),
                imports: BTreeMap::new(),
                aliases: BTreeMap::new(),
                schemas: BTreeMap::new(),
            };
            let lines: Vec<&str> = file.source.lines().collect();
            for stmt in &ast.body {
                match &stmt.node {
                    Stmt::Import(import) => {
                        let alias = import
                            .asname
                            .as_ref()
                            .map_or_else(|| import.name.clone(), |name| name.node.clone());
                        entry.imports.insert(alias, import.path.node.clone());
                    }
                    Stmt::TypeAlias(alias) => {
                        entry.aliases.insert(
                            alias.type_name.node.get_name(),
                            AliasEntry {
                                ty: alias.ty.node.clone(),
                                doc: extract_leading_comment(&lines, stmt.line),
                            },
                        );
                    }
                    Stmt::Schema(schema) => {
                        let name = schema.name.node.clone();
                        entry.schemas.insert(
                            name.clone(),
                            SchemaEntry {
                                name,
                                module: file.module.clone(),
                                key_prefix: file.key_prefix.clone(),
                                parent: schema.parent_name.as_ref().map(|p| p.node.clone()),
                                doc: schema
                                    .doc
                                    .as_ref()
                                    .and_then(|doc| schema_summary(&doc.node)),
                                fields: extract_fields(schema, &lines),
                            },
                        );
                    }
                    _ => {}
                }
            }
            registry
                .packages
                .entry(file.package.clone())
                .or_default()
                .insert(file.module.clone());
            registry
                .pkgpaths
                .entry(file.package.clone())
                .or_insert_with(|| file.package.clone());
            registry
                .pkgpaths
                .entry(file.module.clone())
                .or_insert_with(|| file.package.clone());
            registry.modules.insert(file.module.clone(), entry);
        }
        Ok(registry)
    }

    fn module(&self, name: &str) -> Option<&ModuleEntry> {
        self.modules.get(name)
    }

    /// Resolve a (possibly qualified) KCL type name referenced from `module`.
    fn resolve(&self, module: &str, ident: &Identifier) -> Option<Resolution> {
        let names = ident.get_names();
        let split = names.len().checked_sub(1)?;
        let (qualifier, leaf) = names.split_at(split);
        let leaf = leaf.first()?;
        if qualifier.is_empty() {
            return self.resolve_bare(module, leaf);
        }
        let qualifier = qualifier.join(".");
        let pkgpath = self
            .module(module)
            .and_then(|entry| longest_import(&entry.imports, &qualifier))
            .unwrap_or(qualifier);
        let package = self
            .pkgpaths
            .get(&pkgpath)
            .cloned()
            .unwrap_or_else(|| pkgpath.clone());
        self.resolve_in_package(&package, leaf)
    }

    fn resolve_bare(&self, module: &str, name: &str) -> Option<Resolution> {
        let entry = self.module(module)?;
        if let Some(resolved) = entry.lookup(name) {
            return Some(resolved);
        }
        if let Some(resolved) = self.resolve_in_package(&entry.file.package, name) {
            return Some(resolved);
        }
        let root = entry
            .file
            .package
            .split('.')
            .next()
            .unwrap_or(&entry.file.package);
        let mut root_match: Option<Resolution> = None;
        for package in self.packages.keys() {
            if package.split('.').next() != Some(root) {
                continue;
            }
            let Some(resolved) = self.resolve_in_package(package, name) else {
                continue;
            };
            if root_match.is_some() {
                // Ambiguous inside the same root namespace: never guess.
                return None;
            }
            root_match = Some(resolved);
        }
        root_match
    }

    fn resolve_in_package(&self, package: &str, name: &str) -> Option<Resolution> {
        for module in self.packages.get(package)? {
            if let Some(resolved) = self.module(module)?.lookup(name) {
                return Some(resolved);
            }
        }
        None
    }

    fn schema(&self, resolution: &Resolution) -> Option<&SchemaEntry> {
        self.module(resolution.module())?
            .schemas
            .get(resolution.leaf())
    }

    fn alias(&self, resolution: &Resolution) -> Option<&AliasEntry> {
        self.module(resolution.module())?
            .aliases
            .get(resolution.leaf())
    }

    /// KCL-qualified schema name used as a `pack_schemas` key (`work.Item`, `ext.WorkItem`).
    fn qualified_schema_name(&self, resolution: &Resolution) -> String {
        let prefix = self.schema(resolution).map_or_else(
            || resolution.module().to_owned(),
            |schema| schema.key_prefix.clone(),
        );
        format!("{prefix}.{}", resolution.leaf())
    }

    /// Every `(module, schema)` declared by modules selected for export, in deterministic order.
    fn exported_schemas(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (module, entry) in &self.modules {
            if !entry.file.export {
                continue;
            }
            for name in entry.schemas.keys() {
                out.push((module.clone(), name.clone()));
            }
        }
        out
    }

    /// Canonical definition name: the leaf name when it is globally unique.
    fn canonical_name(&self, resolution: &Resolution) -> String {
        let leaf = resolution.leaf();
        let owners: Vec<&str> = self
            .modules
            .values()
            .filter(|entry| entry.schemas.contains_key(leaf) || entry.aliases.contains_key(leaf))
            .map(|entry| entry.file.module.as_str())
            .collect();
        if owners.len() <= 1 {
            return leaf.to_owned();
        }
        format!("{}_{}", resolution.module().replace('.', "_"), leaf)
    }
}

impl ModuleEntry {
    fn lookup(&self, name: &str) -> Option<Resolution> {
        if self.schemas.contains_key(name) {
            return Some(Resolution::Schema {
                module: self.file.module.clone(),
                name: name.to_owned(),
            });
        }
        if self.aliases.contains_key(name) {
            return Some(Resolution::Alias {
                module: self.file.module.clone(),
                name: name.to_owned(),
            });
        }
        None
    }
}

/// Longest import alias that is a prefix of `qualifier`, translated to a package path.
fn longest_import(imports: &BTreeMap<String, String>, qualifier: &str) -> Option<String> {
    let mut best: Option<(&str, &str)> = None;
    for (alias, path) in imports {
        let matches = qualifier == alias
            || qualifier
                .strip_prefix(alias.as_str())
                .is_some_and(|rest| rest.starts_with('.'));
        if !matches {
            continue;
        }
        if best.is_none_or(|(current, _)| alias.len() > current.len()) {
            best = Some((alias, path));
        }
    }
    let (alias, path) = best?;
    let rest = qualifier.strip_prefix(alias).unwrap_or_default();
    Some(format!("{path}{rest}"))
}

/// Extract one field per `schema` body attribute and assignment.
fn extract_fields(schema: &kcl_ast::ast::SchemaStmt, lines: &[&str]) -> Vec<FieldEntry> {
    let mut fields: Vec<FieldEntry> = Vec::new();
    for stmt in &schema.body {
        match &stmt.node {
            Stmt::SchemaAttr(attr) => {
                let ty = attr.ty.node.clone();
                if matches!(ty, Type::Function(_)) {
                    continue;
                }
                let default = attr
                    .value
                    .as_ref()
                    .and_then(|value| const_value(&value.node));
                let doc = field_doc(attr.doc.as_str(), lines, stmt.line);
                push_field(
                    &mut fields,
                    FieldEntry {
                        name: attr.name.node.clone(),
                        ty: Some(ty),
                        optional: attr.is_optional,
                        doc,
                        default,
                    },
                );
            }
            Stmt::Assign(assign) => {
                let default = const_value(&assign.value.node);
                let doc = field_doc("", lines, stmt.line);
                for target in &assign.targets {
                    push_field(
                        &mut fields,
                        FieldEntry {
                            name: target.node.get_name().to_owned(),
                            ty: assign.ty.as_ref().map(|ty| ty.node.clone()),
                            optional: false,
                            doc: doc.clone(),
                            default: default.clone(),
                        },
                    );
                }
            }
            _ => {}
        }
    }
    fields
}

fn push_field(fields: &mut Vec<FieldEntry>, field: FieldEntry) {
    if let Some(existing) = fields.iter_mut().find(|item| item.name == field.name) {
        *existing = field;
        return;
    }
    fields.push(field);
}

/// Render a field description from the inline `#` comment and the leading `#` lines above it.
fn field_doc(inline: &str, lines: &[&str], line: u64) -> Option<String> {
    let inline = inline.trim().trim_start_matches('#').trim();
    let extracted = extract_item_comment(lines, line);
    match (extracted, inline.is_empty()) {
        (Some(comment), false) => Some(format!("{comment} {inline}")),
        (Some(comment), true) => Some(comment),
        (None, false) => Some(inline.to_owned()),
        (None, true) => None,
    }
}

/// First paragraph of a KCL docstring, with the NumPy `Examples`/`Attributes` sections removed.
fn schema_summary(doc: &str) -> Option<String> {
    let trimmed = doc.trim();
    let stripped = trimmed
        .strip_prefix("\"\"\"")
        .and_then(|rest| rest.strip_suffix("\"\"\""))
        .or_else(|| {
            trimmed
                .strip_prefix("'''")
                .and_then(|rest| rest.strip_suffix("'''"))
        })
        .unwrap_or(trimmed);

    let mut paragraph: Vec<&str> = Vec::new();
    for line in stripped.lines() {
        let line = line.trim();
        if line.eq_ignore_ascii_case("Examples") || line.eq_ignore_ascii_case("Attributes") {
            break;
        }
        if line.is_empty() {
            if paragraph.is_empty() {
                continue;
            }
            break;
        }
        if line.len() >= 3 && line.chars().all(|ch| ch == '-') {
            continue;
        }
        paragraph.push(line);
    }
    let joined = paragraph.join(" ");
    (!joined.is_empty()).then_some(joined)
}

/// Deterministic literal value of a KCL expression, when it is a plain literal.
fn const_value(expr: &Expr) -> Option<Value> {
    match expr {
        Expr::StringLit(lit) => Some(Value::String(lit.value.clone())),
        Expr::NumberLit(lit) => match lit.value {
            kcl_ast::ast::NumberLitValue::Int(value) => Some(json!(value)),
            kcl_ast::ast::NumberLitValue::Float(value) => {
                serde_json::Number::from_f64(value).map(Value::Number)
            }
        },
        Expr::NameConstantLit(lit) => match lit.value {
            kcl_ast::ast::NameConstant::True => Some(Value::Bool(true)),
            kcl_ast::ast::NameConstant::False => Some(Value::Bool(false)),
            kcl_ast::ast::NameConstant::Undefined | kcl_ast::ast::NameConstant::None => None,
        },
        _ => None,
    }
}

fn literal_type_of(value: &Value) -> Option<Type> {
    match value {
        Value::String(text) => Some(Type::Literal(LiteralType::Str(text.clone()))),
        Value::Bool(flag) => Some(Type::Literal(LiteralType::Bool(*flag))),
        Value::Number(number) => number
            .as_i64()
            .map(|int| {
                Type::Literal(LiteralType::Int(kcl_ast::ast::IntLiteralType {
                    value: int,
                    suffix: None,
                }))
            })
            .or_else(|| {
                number
                    .as_f64()
                    .map(|float| Type::Literal(LiteralType::Float(float)))
            }),
        _ => None,
    }
}

/// A flattened schema field after inheritance resolution.
#[derive(Debug, Clone)]
struct FlatField {
    name: String,
    /// Module that declared this field's type; inherited types resolve in their own module.
    module: String,
    ty: Type,
    optional: bool,
    doc: Option<String>,
    default: Option<Value>,
}

/// Emits JSON Schema fragments for one registry and dialect.
struct Emitter<'a> {
    registry: &'a Registry,
    dialect: JsonSchemaDialect,
    /// Expand named vocabulary aliases into inline enums instead of `$ref` (runtime pack schemas).
    inline_aliases: bool,
    /// Canonical name → owning resolution.
    canonical: BTreeMap<String, Resolution>,
}

impl<'a> Emitter<'a> {
    fn new(registry: &'a Registry, dialect: JsonSchemaDialect) -> Self {
        Self {
            registry,
            dialect,
            inline_aliases: false,
            canonical: BTreeMap::new(),
        }
    }

    fn with_inline_aliases(mut self, inline_aliases: bool) -> Self {
        self.inline_aliases = inline_aliases;
        self
    }

    fn enqueue(&mut self, resolution: &Resolution) -> String {
        let canonical = self.registry.canonical_name(resolution);
        self.canonical.insert(canonical.clone(), resolution.clone());
        canonical
    }

    /// Flatten a schema's inherited and declared fields into declaration order.
    fn flatten(&self, schema: &SchemaEntry) -> Result<Vec<FlatField>> {
        let mut fields: Vec<FlatField> = Vec::new();
        if let Some(parent) = &schema.parent {
            let Some(resolution) = self.registry.resolve(&schema.module, parent) else {
                bail!(
                    "unresolved KCL parent schema `{}` of `{}.{}`",
                    parent.get_name(),
                    schema.module,
                    schema.name
                );
            };
            let Some(parent_schema) = self.registry.schema(&resolution) else {
                bail!(
                    "KCL parent `{}` of `{}.{}` is not a schema",
                    parent.get_name(),
                    schema.module,
                    schema.name
                );
            };
            fields = self.flatten(parent_schema)?;
        }

        for field in &schema.fields {
            let inherited = fields
                .iter()
                .find(|existing| existing.name == field.name)
                .cloned();
            let ty = match (&field.ty, &field.default) {
                (Some(Type::Literal(literal)), _) => Type::Literal(literal.clone()),
                (Some(ty), _) => ty.clone(),
                (None, Some(value)) => literal_type_of(value).unwrap_or_else(|| {
                    inherited
                        .as_ref()
                        .map_or(Type::Any, |existing| existing.ty.clone())
                }),
                (None, None) => inherited
                    .as_ref()
                    .map_or(Type::Any, |existing| existing.ty.clone()),
            };
            let merged = FlatField {
                name: field.name.clone(),
                module: inherited
                    .as_ref()
                    .filter(|existing| existing.name == field.name && field.ty.is_none())
                    .map_or_else(|| schema.module.clone(), |existing| existing.module.clone()),
                ty,
                optional: field.optional,
                doc: field
                    .doc
                    .clone()
                    .or_else(|| inherited.as_ref().and_then(|existing| existing.doc.clone())),
                default: field.default.clone(),
            };
            if let Some(existing) = fields.iter_mut().find(|item| item.name == merged.name) {
                *existing = merged;
            } else {
                fields.push(merged);
            }
        }
        Ok(fields)
    }

    /// Convert a KCL type into a JSON Schema fragment.
    fn type_schema(&mut self, module: &str, ty: &Type) -> Result<Value> {
        match ty {
            Type::Any => Ok(json!({})),
            Type::Basic(basic) => Ok(match basic {
                BasicType::Bool => json!({"type": "boolean"}),
                BasicType::Int => json!({"type": "integer", "format": "int64"}),
                BasicType::Float => json!({"type": "number", "format": "double"}),
                BasicType::Str => json!({"type": "string"}),
            }),
            Type::Literal(literal) => Ok(literal_schema(literal)),
            Type::List(list) => {
                let mut schema = Map::new();
                schema.insert("type".to_owned(), json!("array"));
                if let Some(inner) = &list.inner_type {
                    let items = self.type_schema(module, &inner.node)?;
                    if !is_empty_schema(&items) {
                        schema.insert("items".to_owned(), items);
                    }
                }
                Ok(Value::Object(schema))
            }
            Type::Dict(dict) => {
                let mut schema = Map::new();
                schema.insert("type".to_owned(), json!("object"));
                if let Some(value) = &dict.value_type {
                    let values = self.type_schema(module, &value.node)?;
                    if !is_empty_schema(&values) {
                        schema.insert("additionalProperties".to_owned(), values);
                    }
                }
                Ok(Value::Object(schema))
            }
            Type::Union(union) => self.union_schema(module, &union.type_elements),
            Type::Named(ident) => self.named_schema(module, ident),
            Type::Function(_) => Ok(json!({})),
        }
    }

    fn union_schema(
        &mut self,
        module: &str,
        elements: &[kcl_ast::ast::NodeRef<Type>],
    ) -> Result<Value> {
        let mut variants: Vec<&Type> = Vec::new();
        let mut nullable = false;
        for element in elements {
            if is_none_type(&element.node) {
                nullable = true;
                continue;
            }
            variants.push(&element.node);
        }

        if !variants.is_empty() {
            let mut literals: Vec<String> = Vec::new();
            let mut all_literal = true;
            for variant in &variants {
                match self.string_literals(module, variant)? {
                    Some(values) => literals.extend(values),
                    None => {
                        all_literal = false;
                        break;
                    }
                }
            }
            if all_literal {
                return Ok(string_enum_schema(literals));
            }
        }

        let mut schemas: Vec<Value> = Vec::new();
        for variant in variants {
            let schema = self.type_schema(module, variant)?;
            if !schemas.contains(&schema) {
                schemas.push(schema);
            }
        }
        if nullable {
            schemas.push(json!({"type": "null"}));
        }
        match schemas.len() {
            0 => Ok(json!({})),
            1 => Ok(schemas.pop().unwrap()),
            _ => Ok(json!({ "oneOf": schemas })),
        }
    }

    /// Expand a type that is only made of string literals (through alias indirection).
    fn string_literals(&self, module: &str, ty: &Type) -> Result<Option<Vec<String>>> {
        match ty {
            Type::Literal(LiteralType::Str(value)) => Ok(Some(vec![value.clone()])),
            Type::Union(union) => {
                let mut out = Vec::new();
                for element in &union.type_elements {
                    match self.string_literals(module, &element.node)? {
                        Some(values) => out.extend(values),
                        None => return Ok(None),
                    }
                }
                Ok(Some(out))
            }
            Type::Named(ident) if self.inline_aliases => {
                let Some(resolution) = self.registry.resolve(module, ident) else {
                    return Err(unresolved_error(module, ident));
                };
                let Some(alias) = self.registry.alias(&resolution) else {
                    return Ok(None);
                };
                self.string_literals(resolution.module(), &alias.ty)
            }
            _ => Ok(None),
        }
    }

    fn named_schema(&mut self, module: &str, ident: &Identifier) -> Result<Value> {
        let name = ident.get_name();
        if name == "None" {
            return Ok(json!({"type": "null"}));
        }
        if name == "Any" || name == "any" {
            return Ok(json!({}));
        }
        let Some(resolution) = self.registry.resolve(module, ident) else {
            return Err(unresolved_error(module, ident));
        };

        if self.inline_aliases
            && let Some(alias) = self.registry.alias(&resolution)
            && let Some(values) = self.string_literals(resolution.module(), &alias.ty)?
        {
            let mut schema = string_enum_schema(values);
            if let (Some(object), Some(doc)) = (schema.as_object_mut(), alias.doc.as_ref()) {
                object.insert("description".to_owned(), json!(doc));
            }
            return Ok(schema);
        }

        let canonical = self.enqueue(&resolution);
        let mut schema = Map::new();
        schema.insert("$ref".to_owned(), json!(self.dialect.ref_uri(&canonical)));
        if self.dialect.is_workbench()
            && matches!(resolution, Resolution::Schema { .. })
            && self
                .registry
                .schema(&resolution)
                .is_some_and(|schema| schema.name.ends_with("Ref"))
        {
            schema.insert("x-ael-ref".to_owned(), Value::Bool(true));
            if let Some(kind) = self.reference_kind(&resolution)? {
                schema.insert("x-ael-ref-kind".to_owned(), Value::String(kind));
            }
        }
        Ok(Value::Object(schema))
    }

    /// Discriminator value carried by a `*Ref` schema (`kind = "requirement"`, or its own name).
    fn reference_kind(&self, resolution: &Resolution) -> Result<Option<String>> {
        let Some(schema) = self.registry.schema(resolution) else {
            return Ok(None);
        };
        let fields = self.flatten(schema)?;
        if let Some(kind) = fields.iter().find(|field| field.name == "kind")
            && let Type::Literal(LiteralType::Str(value)) = &kind.ty
        {
            return Ok(Some(value.clone()));
        }
        let leaf = resolution.leaf();
        if leaf == "Ref" {
            return Ok(None);
        }
        Ok(leaf.strip_suffix("Ref").map(to_snake_case))
    }

    /// Emit a full object schema for one schema declaration.
    fn schema_object(&mut self, resolution: &Resolution) -> Result<Map<String, Value>> {
        let Some(schema) = self.registry.schema(resolution) else {
            bail!(
                "`{}.{}` is not a schema",
                resolution.module(),
                resolution.leaf()
            );
        };
        let fields = self.flatten(schema)?;

        let mut properties = Map::new();
        let mut required: Vec<Value> = Vec::new();
        let mut order: Vec<Value> = Vec::new();
        for field in &fields {
            let mut property = self.type_schema(&field.module, &field.ty)?;
            if let Some(object) = property.as_object_mut() {
                if let Some(doc) = &field.doc {
                    object.insert("description".to_owned(), json!(doc));
                }
                // Draft-07 validators (and `typify`) ignore every keyword next to `$ref`, so a
                // default on a referenced vocabulary would silently disappear.
                let is_ref = object.contains_key("$ref");
                if let Some(default) = &field.default
                    && (!is_ref || self.dialect.is_workbench())
                {
                    object.insert("default".to_owned(), default.clone());
                }
            }
            if !field.optional {
                required.push(json!(field.name));
            }
            order.push(json!(field.name));
            properties.insert(field.name.clone(), property);
        }

        let mut object = Map::new();
        object.insert("type".to_owned(), json!("object"));
        if let Some(doc) = &schema.doc {
            object.insert("description".to_owned(), json!(doc));
        }
        if self.dialect.is_workbench() {
            object.insert(
                "x-ael-kcl-schema".to_owned(),
                json!(self.registry.qualified_schema_name(resolution)),
            );
            if let Some(parent) = self.parent_qualified_name(resolution) {
                object.insert("x-ael-base-schema".to_owned(), json!(parent));
            }
            object.insert("x-ael-field-order".to_owned(), Value::Array(order));
            if schema.name.ends_with("Ref") {
                object.insert("x-ael-ref".to_owned(), Value::Bool(true));
                if let Some(kind) = self.reference_kind(resolution)? {
                    object.insert("x-ael-ref-kind".to_owned(), Value::String(kind));
                }
            }
        }
        object.insert("properties".to_owned(), Value::Object(properties));
        if !required.is_empty() {
            object.insert("required".to_owned(), Value::Array(required));
        }
        Ok(object)
    }

    /// KCL-qualified name of a schema's immediate parent.
    fn parent_qualified_name(&self, resolution: &Resolution) -> Option<String> {
        let schema = self.registry.schema(resolution)?;
        let parent = schema.parent.as_ref()?;
        let resolved = self.registry.resolve(&schema.module, parent)?;
        Some(self.registry.qualified_schema_name(&resolved))
    }

    /// Emit the definition body for a queued canonical name.
    fn definition(&mut self, canonical: &str) -> Result<Value> {
        let Some(resolution) = self.canonical.get(canonical).cloned() else {
            bail!("definition `{canonical}` was queued but never resolved");
        };
        if let Some(alias) = self.registry.alias(&resolution) {
            let mut schema = self.type_schema(resolution.module(), &alias.ty)?;
            if let Some(object) = schema.as_object_mut() {
                if let Some(doc) = &alias.doc {
                    object.insert("description".to_owned(), json!(doc));
                }
                if self.dialect.is_workbench() {
                    object.insert(
                        "x-ael-kcl-alias".to_owned(),
                        json!(format!("{}.{}", resolution.module(), resolution.leaf())),
                    );
                }
            }
            return Ok(schema);
        }
        let mut map = self.schema_object(&resolution)?;
        if self.dialect.is_workbench()
            && let Some(pack) = self
                .registry
                .module(resolution.module())
                .and_then(|entry| entry.file.pack)
        {
            map.insert("x-ael-pack".to_owned(), json!(pack.as_ref()));
        }
        Ok(Value::Object(map))
    }

    /// Emit every queued definition, following newly discovered references to a fixed point.
    fn drain_definitions(&mut self) -> Result<BTreeMap<String, Value>> {
        let mut emitted: BTreeMap<String, Value> = BTreeMap::new();
        loop {
            let pending: Vec<String> = self
                .canonical
                .keys()
                .filter(|name| !emitted.contains_key(*name))
                .cloned()
                .collect();
            if pending.is_empty() {
                break;
            }
            for name in pending {
                let schema = self.definition(&name)?;
                emitted.insert(name, schema);
            }
        }
        Ok(emitted)
    }
}

fn unresolved_error(module: &str, ident: &Identifier) -> anyhow::Error {
    anyhow::anyhow!(
        "unresolved KCL type `{}` referenced from module `{module}`; the ontology JSON Schema \
         pipeline refuses to degrade it to `{{}}`",
        ident.get_name()
    )
}

fn is_empty_schema(value: &Value) -> bool {
    value.as_object().is_some_and(Map::is_empty)
}

fn is_none_type(ty: &Type) -> bool {
    matches!(ty, Type::Named(ident) if ident.get_name() == "None")
}

fn to_snake_case(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 4);
    for (index, ch) in value.char_indices() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn literal_schema(literal: &LiteralType) -> Value {
    match literal {
        LiteralType::Bool(value) => json!({"type": "boolean", "const": value}),
        LiteralType::Int(literal) => json!({"type": "integer", "const": literal.value}),
        LiteralType::Float(value) => json!({"type": "number", "const": value}),
        LiteralType::Str(value) => json!({"type": "string", "const": value}),
    }
}

fn string_enum_schema(values: Vec<String>) -> Value {
    let mut unique: Vec<String> = Vec::with_capacity(values.len());
    for value in values {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    match unique.len() {
        0 => json!({"type": "string"}),
        1 => json!({"type": "string", "const": unique[0]}),
        _ => json!({"type": "string", "enum": unique}),
    }
}

/// Extract the full ontology JSON Schema from the embedded `schema/**/*.k` sources.
///
/// The result contains every named `type` alias (closed vocabularies such as `EntityKind`,
/// `WorkStatus`, or `BoundOp`) and every `schema` declaration (core ontology and built-in packs)
/// under `$defs` (Draft 2020-12) or `definitions` (Draft-07). It is fully deterministic and does
/// not read the repository working directory.
///
/// # Errors
/// Returns an error if an embedded `.k` file fails to parse or references an unknown type.
pub fn extract_ontology_json_schema(dialect: JsonSchemaDialect) -> Result<Value> {
    let files = ontology_source_files();
    let registry = Registry::build(&files)?;
    let mut emitter = Emitter::new(&registry, dialect);
    for (module, name) in registry.exported_schemas() {
        emitter.enqueue(&Resolution::Schema { module, name });
    }
    for (module, entry) in &registry.modules {
        for name in entry.aliases.keys() {
            emitter.enqueue(&Resolution::Alias {
                module: module.clone(),
                name: name.clone(),
            });
        }
        for name in entry.schemas.keys() {
            emitter.enqueue(&Resolution::Schema {
                module: module.clone(),
                name: name.clone(),
            });
        }
    }
    let defs = emitter.drain_definitions()?;

    let mut document = Map::new();
    document.insert("$schema".to_owned(), json!(dialect.schema_uri()));
    document.insert(
        "title".to_owned(),
        json!("AEL ontology (generated from schema/**/*.k)"),
    );
    document.insert(
        "description".to_owned(),
        json!(
            "Lossless JSON Schema projection of AEL's KCL ontology. Generated by \
             ael_kcl::extract_ontology_json_schema; never edit by hand."
        ),
    );
    document.insert(
        dialect.defs_key().to_owned(),
        Value::Object(defs.into_iter().collect()),
    );
    // Workspace feature unification can enable serde_json's preserve_order. Keep snapshots
    // byte-identical across builds. KCL declaration order lives in x-ael-field-order.
    let mut document = Value::Object(document);
    document.sort_all_objects();
    Ok(document)
}

/// Embedded ontology and pack modules as extraction inputs.
fn ontology_source_files() -> Vec<SourceFile> {
    let mut files: Vec<SourceFile> = Vec::new();
    for (rel_path, content) in ONTOLOGY_FILES {
        if !rel_path.ends_with(".k") {
            continue;
        }
        let stem = rel_path.strip_suffix(".k").unwrap_or(rel_path);
        files.push(SourceFile::new(
            format!("ael.{}", stem.replace('/', ".")),
            "ael".to_owned(),
            "ael".to_owned(),
            format!("schema/ael/{rel_path}"),
            (*content).to_owned(),
        ));
    }
    for (pack, rel_path, content) in PACK_FILES {
        let stem = rel_path.strip_suffix(".k").unwrap_or(rel_path);
        files.push(
            SourceFile::new(
                format!("{}.{}", pack.as_ref(), stem.replace('/', ".")),
                pack.as_ref().to_owned(),
                format!("packs.{}", pack.as_ref()),
                format!("schema/packs/{rel_path}"),
                (*content).to_owned(),
            )
            .with_pack(Some(*pack))
            .exported(),
        );
    }
    files
}

/// Extract effective Draft 2020-12 JSON Schemas for every schema declared by the compiled
/// workspace's built-in packs (`.gen/packs/**`) and repo-local `.ael/ext/**/*.k` subclasses.
///
/// Keys are KCL-qualified schema names (`work.Item`, `security.Label`, `ext.WorkItem`); each value is
/// a self-contained Draft 2020-12 document with a local `$defs` for referenced helper schemas.
/// Named vocabulary aliases are expanded inline so a workbench column never has to follow a `$ref`
/// to discover an item's status or priority vocabulary.
///
/// # Errors
/// Returns an error if any staged `.k` file fails to parse or references an unknown type.
pub(crate) fn extract_workspace_pack_schemas(
    ael_dir: &Path,
    gen_dir: &Path,
    enabled_packs: &BTreeSet<PackId>,
    hierarchy: &SchemaHierarchy,
) -> Result<BTreeMap<String, Value>> {
    let mut files: Vec<SourceFile> = Vec::new();

    for (module, path) in kcl_files_with_module(&gen_dir.join("ael"), "ael")? {
        push_parsed(
            &mut files,
            SourceFile::new(
                module,
                "ael".to_owned(),
                "ael".to_owned(),
                path.to_string_lossy().into_owned(),
                read_source(&path)?,
            ),
        );
    }

    for pack in enabled_packs {
        for (module, path) in
            kcl_files_with_module(&gen_dir.join("packs").join(pack.as_ref()), pack.as_ref())?
        {
            push_parsed(
                &mut files,
                SourceFile::new(
                    module,
                    pack.as_ref().to_owned(),
                    format!("packs.{}", pack.as_ref()),
                    path.to_string_lossy().into_owned(),
                    read_source(&path)?,
                )
                .with_pack(Some(*pack))
                .exported(),
            );
        }
    }

    for (module, path) in kcl_files_with_module(&ael_dir.join("ext"), "ext")? {
        push_parsed(
            &mut files,
            SourceFile::new(
                module,
                "ext".to_owned(),
                "ext".to_owned(),
                path.to_string_lossy().into_owned(),
                read_source(&path)?,
            )
            .exported(),
        );
    }

    if files.is_empty() {
        return Ok(BTreeMap::new());
    }

    let registry = Registry::build(&files)?;
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for (module, name) in registry.exported_schemas() {
        let resolution = Resolution::Schema { module, name };
        let qualified = registry.qualified_schema_name(&resolution);
        let Some((pack, base_schema)) = hierarchy.resolve_pack_base(&qualified) else {
            continue;
        };
        if let Some(schema) =
            build_pack_schema(&registry, &resolution, &qualified, pack, base_schema)
        {
            out.insert(qualified, schema);
        }
    }
    Ok(out)
}

/// Build one self-contained Draft 2020-12 schema document, or `None` when it cannot resolve.
///
/// A schema with an unresolvable type cannot have compiled either; pass 1 already reported it as a
/// `spec/schema` diagnostic, so runtime extraction skips it rather than failing the whole
/// compilation. The embedded ontology path stays strict (see [`extract_ontology_json_schema`]).
fn build_pack_schema(
    registry: &Registry,
    resolution: &Resolution,
    qualified: &str,
    pack: PackId,
    base_schema: &str,
) -> Option<Value> {
    let mut emitter =
        Emitter::new(registry, JsonSchemaDialect::Draft2020_12).with_inline_aliases(true);
    let root = emitter.enqueue(resolution);
    let mut map = emitter.schema_object(resolution).ok()?;
    let mut defs = emitter.drain_definitions().ok()?;
    defs.remove(&root);

    map.insert(
        "$schema".to_owned(),
        json!(JsonSchemaDialect::Draft2020_12.schema_uri()),
    );
    map.insert("x-ael-kcl-schema".to_owned(), json!(qualified));
    map.insert("x-ael-pack".to_owned(), json!(pack.as_ref()));
    if base_schema != qualified {
        map.insert("x-ael-base-schema".to_owned(), json!(base_schema));
    }
    if !defs.is_empty() {
        map.insert(
            "$defs".to_owned(),
            Value::Object(defs.into_iter().collect()),
        );
    }
    Some(Value::Object(map))
}

/// Collect a module unless its source fails to parse; pass 1 already reported that as a diagnostic.
fn push_parsed(files: &mut Vec<SourceFile>, file: SourceFile) {
    if parse_file_force_errors(&file.path, Some(file.source.clone())).is_ok() {
        files.push(file);
    }
}

/// Every `.k` file under `dir` named `<prefix>.<relative path>` with directory separators as dots.
fn kcl_files_with_module(dir: &Path, prefix: &str) -> Result<Vec<(String, PathBuf)>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in WalkDir::new(dir).sort_by_file_name() {
        let entry = entry.with_context(|| format!("walk {}", dir.display()))?;
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("k") {
            continue;
        }
        let rel = path.strip_prefix(dir).unwrap_or(path);
        let parts: Vec<String> = rel
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        let stem = parts
            .last()
            .map_or_else(String::new, |last| last.trim_end_matches(".k").to_owned());
        let mut module_parts: Vec<String> = parts[..parts.len().saturating_sub(1)].to_vec();
        module_parts.push(stem);
        let module = format!("{prefix}.{}", module_parts.join("."));
        out.push((module, path.to_path_buf()));
    }
    Ok(out)
}

fn read_source(path: &Path) -> Result<String> {
    fs_err::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definitions(dialect: JsonSchemaDialect) -> Map<String, Value> {
        let doc = extract_ontology_json_schema(dialect).expect("ontology schema");
        doc[dialect.defs_key()]
            .as_object()
            .cloned()
            .expect("definitions")
    }

    #[test]
    fn draft07_preserves_literal_unions_as_named_definitions() {
        let defs = definitions(JsonSchemaDialect::Draft07);
        assert_eq!(defs["EntityKind"]["type"], json!("string"));
        assert_eq!(
            defs["EntityKind"]["enum"],
            json!([
                "requirement",
                "constraint",
                "invariant",
                "measure",
                "component",
                "interface",
                "state",
                "operation",
                "flow",
                "config",
                "decision",
                "tradeoff",
                "assumption"
            ])
        );
        assert_eq!(defs["BoundOp"]["enum"], json!(["<=", "<", ">=", ">", "=="]));
        assert_eq!(
            defs["WorkStatus"]["enum"],
            json!([
                "proposed",
                "ready",
                "in_progress",
                "blocked",
                "deferred",
                "done"
            ])
        );
        assert!(
            defs["Bound"]["properties"]["op"]["$ref"]
                .as_str()
                .is_some_and(|uri| uri.starts_with("#/definitions/")),
            "Bound.op must reference the neutral BoundOp definition"
        );
        assert_eq!(
            defs["Bound"]["properties"]["limit"]["oneOf"],
            json!([
                {"type": "number", "format": "double"},
                {"type": "integer", "format": "int64"}
            ])
        );
        assert_eq!(defs["Bound"]["required"], json!(["measure", "op", "limit"]));
        assert_eq!(
            defs["Bound"]["properties"]["workload"]["type"],
            json!("string")
        );
    }

    #[test]
    fn draft2020_12_annotates_workbench_fields_and_refs() {
        let defs = definitions(JsonSchemaDialect::Draft2020_12);
        let requirement = &defs["Requirement"];
        assert_eq!(
            requirement["properties"]["kind"],
            json!({
                "type": "string",
                "const": "requirement",
                "default": "requirement",
                "description": "Fixed discriminator set automatically by each concrete entity schema."
            })
        );
        assert_eq!(requirement["x-ael-base-schema"], json!("ael.Entity"));
        assert_eq!(
            requirement["x-ael-field-order"],
            json!([
                "title",
                "statement",
                "description",
                "rationale",
                "id",
                "kind",
                "subtype",
                "bounds"
            ])
        );
        assert!(requirement["required"].as_array().is_some_and(|required| {
            required.contains(&json!("statement")) && !required.contains(&json!("description"))
        }));

        let component = &defs["Component"];
        assert_eq!(component["properties"]["parent"]["x-ael-ref"], json!(true));
        assert_eq!(
            component["properties"]["parent"]["x-ael-ref-kind"],
            json!("component")
        );
        assert_eq!(
            component["properties"]["visibility"]["$ref"],
            json!("#/$defs/Visibility")
        );
        assert_eq!(
            component["properties"]["visibility"]["default"],
            json!("public")
        );
        assert!(
            component["properties"]["visibility"]["description"]
                .as_str()
                .is_some_and(|doc| doc.contains("private to")),
            "field comments must survive as descriptions"
        );
        assert_eq!(defs["Visibility"]["enum"], json!(["public", "internal"]));
        let draft07 = definitions(JsonSchemaDialect::Draft07);
        assert_eq!(
            draft07["Component"]["properties"]["visibility"]["$ref"],
            json!("#/definitions/Visibility")
        );
        assert_eq!(
            draft07["Component"]["properties"]["external"]["type"],
            json!("boolean")
        );
        assert_eq!(
            draft07["Component"]["properties"]["external"]["default"],
            json!(false)
        );
        assert_eq!(
            defs["ConcurrencyModel"]["enum"],
            json!([
                "immutable",
                "single_owner",
                "append_only",
                "mutex",
                "rwlock",
                "atomic",
                "mvcc"
            ])
        );
    }

    #[test]
    fn ontology_schema_is_deterministic_across_calls() {
        let first = extract_ontology_json_schema(JsonSchemaDialect::Draft2020_12).expect("first");
        let second = extract_ontology_json_schema(JsonSchemaDialect::Draft2020_12).expect("second");
        assert_eq!(
            serde_json::to_string(&first).expect("serialize"),
            serde_json::to_string(&second).expect("serialize")
        );
    }

    #[test]
    fn unresolved_types_fail_loudly_instead_of_degrading_to_empty_schema() {
        let files = vec![SourceFile::new(
            "test".to_owned(),
            "test".to_owned(),
            "test".to_owned(),
            "test.k".to_owned(),
            "schema Broken:\n    field: unknown_type\n".to_owned(),
        )];
        let registry = Registry::build(&files).expect("registry");
        let mut emitter = Emitter::new(&registry, JsonSchemaDialect::Draft2020_12);
        let resolution = Resolution::Schema {
            module: "test".to_owned(),
            name: "Broken".to_owned(),
        };
        let error = emitter
            .schema_object(&resolution)
            .expect_err("unresolved type must fail");
        assert!(error.to_string().contains("unresolved KCL type"));
    }

    #[test]
    fn module_names_are_derived_from_relative_paths() {
        let temp = tempfile::tempdir().expect("tempdir");
        let ext = temp.path().join("ext");
        std::fs::create_dir_all(ext.join("nested")).expect("mkdir");
        std::fs::write(ext.join("work.k"), "import ael\n").expect("write");
        std::fs::write(ext.join("nested/domain.k"), "import ael\n").expect("write");
        let modules: Vec<String> = kcl_files_with_module(&ext, "ext")
            .expect("modules")
            .into_iter()
            .map(|(module, _)| module)
            .collect();
        assert_eq!(modules, vec!["ext.nested.domain", "ext.work"]);
    }
}
