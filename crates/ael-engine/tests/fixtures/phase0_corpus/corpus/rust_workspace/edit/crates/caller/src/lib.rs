pub mod api;
use crate::api::run;
use secret::hidden;
#[cfg(test)]
mod tests { use secret::hidden; #[test] fn smoke() { hidden(); } }