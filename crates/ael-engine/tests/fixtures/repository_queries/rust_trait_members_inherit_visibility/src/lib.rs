
pub trait Api { fn required(); fn provided() {} const LIMIT: usize; type Item; }
trait Local { fn required(); }
pub(crate) trait Shared { fn required(); }
mod sealed { pub mod nested { pub trait Sealed { fn seal(); type Token; const ID: u8; } } }
pub(crate) mod inner { pub trait Internal { fn call(); } }
struct Impl;
impl Impl { fn helper() {} }
