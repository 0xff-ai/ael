use crate::secret::leak;
fn decode_claims() { leak(); }
pub fn verify_jwt() { decode_claims(); }
pub fn route() {}
