//! Markdown resources for the live workspace and offline documentation.

use std::path::{Component, Path};

use ael_engine::contract::ItemErrorCode;
use ael_engine::{EditContractItem, Engine, EngineError, EngineResult, GuideTopic, doc_reference};
use anyhow::anyhow;
use rmcp::{
    ErrorData as McpError,
    model::{ReadResourceResult, Resource, ResourceContents, ResourceTemplate},
};

/// URI for the compact AEL documentation index.
const DOC_URI: &str = "ael://doc";
/// URI prefix for topic-addressed AEL documentation resources.
const DOC_URI_PREFIX: &str = "ael://doc/";

const MAP_URI: &str = "ael://map";
const SCAN_URI: &str = "ael://scan";
const CONTRACT_URI_PREFIX: &str = "ael://contract/";
const MARKDOWN_MIME_TYPE: &str = "text/markdown";

pub(crate) enum WorkspaceResource {
    Map,
    Scan,
    Contract(String),
}

impl WorkspaceResource {
    pub(crate) fn from_uri(uri: &str) -> Result<Option<Self>, McpError> {
        let resource = match uri {
            MAP_URI => Self::Map,
            SCAN_URI => Self::Scan,
            _ => {
                let Some(raw) = uri.strip_prefix(CONTRACT_URI_PREFIX) else {
                    return Ok(None);
                };
                if raw.contains(['?', '#']) {
                    return Err(McpError::resource_not_found(
                        format!(
                            "encode query and fragment delimiters in contract resource URI `{uri}`"
                        ),
                        None,
                    ));
                }
                Self::Contract(percent_decode_param(uri, raw)?)
            }
        };
        Ok(Some(resource))
    }

    pub(crate) fn render(self, engine: &mut Engine) -> EngineResult<String> {
        match self {
            Self::Map => Ok(engine.map()?.render_markdown()),
            Self::Scan => Ok(engine.scan()?.render_markdown()),
            Self::Contract(path) => render_edit_contract(engine, path, true),
        }
    }
}

pub(crate) fn render_edit_contract(
    engine: &mut Engine,
    path: String,
    require_existing: bool,
) -> EngineResult<String> {
    let relative = Path::new(&path);
    if path.trim().is_empty()
        || path.contains(['\0', '\\'])
        || relative.is_absolute()
        || relative
            .components()
            .any(|part| part == Component::ParentDir)
    {
        return Err(EngineError::InvalidInput(
            "expected a repository-relative path without parent traversal".into(),
        ));
    }

    let batch = engine.edit_contracts(&[path])?;
    let [item] = batch.items.as_slice() else {
        unreachable!("one edit contract item per requested path");
    };
    match item {
        EditContractItem::Ok { file, contract } if require_existing && !contract.exists => {
            Err(EngineError::FileNotFound(file.clone()))
        }
        EditContractItem::Ok { .. } => Ok(batch.render_markdown()),
        EditContractItem::Error { file, error } => {
            let message = format!("`{file}`: {}", error.message);
            Err(match error.code {
                ItemErrorCode::WorkspaceError => EngineError::Io(anyhow!(message)),
                _ => EngineError::InvalidInput(message),
            })
        }
    }
}

fn percent_decode_param(uri: &str, raw: &str) -> Result<String, McpError> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' {
            let hex = |at: usize| bytes.get(at).and_then(|&b| char::from(b).to_digit(16));
            let (Some(hi), Some(lo)) = (hex(idx + 1), hex(idx + 2)) else {
                return Err(McpError::resource_not_found(
                    format!("invalid percent-encoding in resource URI `{uri}`"),
                    None,
                ));
            };
            decoded.push(u8::try_from((hi << 4) | lo).expect("two hex digits fit in a byte"));
            idx += 3;
        } else {
            decoded.push(bytes[idx]);
            idx += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| {
        McpError::resource_not_found(
            format!("invalid UTF-8 percent-encoding in resource URI `{uri}`"),
            None,
        )
    })
}

/// Build the list of named documentation and live workspace resources.
#[must_use]
pub fn list_resources() -> Vec<Resource> {
    let mut resources = Vec::with_capacity(GuideTopic::ALL.len() + 5);

    let mut index_res = Resource::new(DOC_URI, "ael-doc")
        .with_title("AEL documentation index")
        .with_description("Index of AEL guides, KCL schema templates, rules, and command guidance.")
        .with_mime_type(MARKDOWN_MIME_TYPE);
    if let Ok(report) = doc_reference(&[], false) {
        index_res = index_res.with_size(report.render_markdown().len() as u64);
    }
    resources.push(index_res);

    for topic in GuideTopic::ALL {
        let slug = topic.slug();
        let markdown = topic.markdown();
        resources.push(
            Resource::new(format!("{DOC_URI_PREFIX}{slug}"), format!("ael-doc-{slug}"))
                .with_title(topic.title())
                .with_description(topic.description())
                .with_mime_type(MARKDOWN_MIME_TYPE)
                .with_size(markdown.len() as u64),
        );
    }

    let mut schema_res = Resource::new(format!("{DOC_URI_PREFIX}schema"), "ael-doc-schema")
        .with_title("AEL KCL schema index")
        .with_description(
            "Compact index of KCL schemas, types, and helpers; open a schema topic for its template.",
        )
        .with_mime_type(MARKDOWN_MIME_TYPE);
    if let Ok(report) = doc_reference(&["schema".to_owned()], false) {
        schema_res = schema_res.with_size(report.render_markdown().len() as u64);
    }
    resources.push(schema_res);

    let mut rules_res = Resource::new(format!("{DOC_URI_PREFIX}rules"), "ael-doc-rules")
        .with_title("AEL rules index")
        .with_description("Rules with default severity, waivability, and fix guidance.")
        .with_mime_type(MARKDOWN_MIME_TYPE);
    if let Ok(report) = doc_reference(&["rules".to_owned()], false) {
        rules_res = rules_res.with_size(report.render_markdown().len() as u64);
    }
    resources.push(rules_res);

    resources.extend([
        Resource::new(MAP_URI, "ael-map")
            .with_title("System map")
            .with_description("Live components, what each owns and must not depend on, and the system-wide rules.")
            .with_mime_type(MARKDOWN_MIME_TYPE),
        Resource::new(SCAN_URI, "ael-scan")
            .with_title("Workspace scan")
            .with_description("Live subsystem map and import directions, including repositories without an AEL corpus.")
            .with_mime_type(MARKDOWN_MIME_TYPE),
    ]);

    resources
}

/// Build the URI template list for documentation topics and file contracts.
#[must_use]
pub fn list_resource_templates() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new("ael://doc/{+topic}", "ael-doc-topic")
            .with_title("AEL documentation topic")
            .with_description(
                "One AEL doc topic: guide, `schema`, `rules`, `languages`, or schema/rule name.",
            )
            .with_mime_type(MARKDOWN_MIME_TYPE),
        ResourceTemplate::new(format!("{CONTRACT_URI_PREFIX}{{+path}}"), "ael-contract")
            .with_title("Edit contract")
            .with_description(
                "Live edit contract for an existing repository-relative file or directory.",
            )
            .with_mime_type(MARKDOWN_MIME_TYPE),
    ]
}

/// Resolve and read an `ael://doc` or `ael://doc/{+topic}` MCP resource URI.
///
/// # Errors
/// Returns `McpError::resource_not_found` if `uri` has malformed percent-encoding or does not match
/// a known documentation topic.
pub fn read_resource(uri: &str) -> Result<ReadResourceResult, McpError> {
    let text = if uri == DOC_URI {
        doc_reference(&[], false)
            .map_err(|err| {
                McpError::resource_not_found(
                    format!("failed to load AEL doc resource `{uri}`: {err}"),
                    None,
                )
            })?
            .render_markdown()
    } else if let Some(raw_topic) = uri.strip_prefix(DOC_URI_PREFIX) {
        let decoded_topic = percent_decode_param(uri, raw_topic)?;
        let topic = decoded_topic.trim();
        if topic.is_empty() {
            return Err(McpError::resource_not_found(
                format!("missing doc topic in `{uri}` (use `ael://doc` or `ael://doc/<topic>`)"),
                None,
            ));
        }
        doc_reference(&[topic.to_owned()], false)
            .map_err(|err| match err {
                EngineError::UnknownTopic(t) => McpError::resource_not_found(
                    format!("unknown doc topic `{t}`; read `ael://doc` for available topics"),
                    None,
                ),
                other => McpError::resource_not_found(
                    format!("unknown AEL doc resource `{uri}`: {other}"),
                    None,
                ),
            })?
            .render_markdown()
    } else {
        return Err(McpError::resource_not_found(
            format!("resource not found: `{uri}` (expected `ael://doc` or `ael://doc/<topic>`)"),
            None,
        ));
    };

    Ok(markdown_resource(uri, text))
}

pub(crate) fn markdown_resource(uri: &str, text: String) -> ReadResourceResult {
    ReadResourceResult::new(vec![
        ResourceContents::text(text, uri).with_mime_type(MARKDOWN_MIME_TYPE),
    ])
}
