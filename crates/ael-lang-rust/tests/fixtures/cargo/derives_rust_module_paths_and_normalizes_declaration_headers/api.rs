use crate::x;
pub struct Api<T> { value: T }
impl<T> Api<T> {
    pub fn run(
        &self, n: [u8; 2]
    ) -> u8 { n[0] }
}