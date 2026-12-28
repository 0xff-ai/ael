pub mod sub;
mod types;
pub use types::Mode;
pub mod nested {
    use crate::*;
    use Mode as Local;
    pub fn pick() -> Local { sub::run(); Local::On }
}
pub mod self_glob {
    use self::*;
    pub use Missing;
}
