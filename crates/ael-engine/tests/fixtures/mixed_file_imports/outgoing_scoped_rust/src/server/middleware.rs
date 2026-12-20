pub fn route() {}

mod auth_scope {
    use crate::secret::leak;
    pub fn verify_jwt() { leak(); }
}
