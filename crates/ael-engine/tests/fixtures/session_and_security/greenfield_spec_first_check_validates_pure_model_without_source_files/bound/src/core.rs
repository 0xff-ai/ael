pub fn double(value: u8) -> u16 {
    u16::from(value) * 2
}

#[test]
fn computes_without_api() {
    assert_eq!(double(200), 400);
}
