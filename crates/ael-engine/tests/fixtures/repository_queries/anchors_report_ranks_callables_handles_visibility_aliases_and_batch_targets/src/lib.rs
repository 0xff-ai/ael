pub fn recall() {}
pub struct Client;
impl Client { pub fn call(&self) {} }
pub fn call() {}
pub fn run() {}
pub(crate) fn hidden() {}
fn private() {}
pub fn add_routes() {}
#[cfg(test)]
mod tests {
    #[test]
    fn inline_ok() { super::run(); }
}
