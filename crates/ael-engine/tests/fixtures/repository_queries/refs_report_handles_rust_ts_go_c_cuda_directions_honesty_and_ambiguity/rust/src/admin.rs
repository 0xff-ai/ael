use crate::config::reload as reload_cfg;
pub fn handle() -> bool { reload_cfg() }
#[cfg(test)] mod t { use crate::config::reload; #[test] fn admin_check() { assert!(reload()); } }
