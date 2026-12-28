use forbidden_crate::secret::leak;
use forbidden_crate::TopLevel;

pub fn entry() {
    let _ = TopLevel;
    leak();
}
