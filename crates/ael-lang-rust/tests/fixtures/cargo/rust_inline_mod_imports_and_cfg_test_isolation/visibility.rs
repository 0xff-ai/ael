pub fn real_api() {}
#[cfg(test)]
pub fn direct_test_helper() {}
#[cfg(test)]
pub mod test_helpers {
    pub struct FakeClock;
    impl FakeClock { pub fn now() -> u64 { 0 } }
    pub fn make_fixture() {}
}
