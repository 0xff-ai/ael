pub fn reload() -> bool { true }
#[cfg(test)] mod t { #[test] fn reload_unit() { assert!(super::reload()); } }
