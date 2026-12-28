
mod docs;
mod types;
pub use types::Mode;
use std::{env, fmt};
use crate::docs as guide;
use serde_json as json;
fn run(_: fmt::Result) { guide::read(); docs::read(); env::args(); json::to_string(&1); }
mod nested {
    use crate::*;
    use Mode as Local;
    fn run() { ::env::lookup(); }
}
