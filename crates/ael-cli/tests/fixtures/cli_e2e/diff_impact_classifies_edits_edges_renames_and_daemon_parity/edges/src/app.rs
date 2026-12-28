use crate::storage::read_secret;
use crate::util::helper;
pub fn handle() -> i32 { read_secret() + helper() }
