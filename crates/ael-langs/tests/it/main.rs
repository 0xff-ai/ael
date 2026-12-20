macro_rules! index_with {
    ($($file:expr => $body:expr),+ $(,)?) => {{
        let mut index = ael_langs::builtins().new_index();
        $(index.insert($file, $body);)+
        index
    }};
}

mod conventions_overlay;
mod cross_language;
mod hardening;
mod manifest_conformance;
mod manifest_discovery;
mod projections;
mod properties;
mod resolver_contract;
mod routing;
mod source_set;
#[path = "../support/mod.rs"]
mod support;
mod type_proof;
