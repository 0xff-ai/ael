
    use crate::error::LockResultExt;
    use crate::tree_store::page_store::{header, page_manager};
    pub const MAX_PAGES: usize = 1024;
    pub static ENGINE_STATE: u64 = 0;
    pub struct Database<B> { backend: B }
    pub enum Mode { Read, Write }
    pub trait Storage { fn sync(&self); }
    pub type PageId = u64;
    impl<B> Database<B> {
        pub const VERSION: u32 = 1;
        pub fn open() {
            const LOCAL_ONLY: usize = 9;
            fn inner_local() {}
            let _ = LOCAL_ONLY;
            inner_local();
        }
        pub fn compact(&mut self) {}
    }
    impl Drop for Database<()> { fn drop(&mut self) {} }
    #[test]
    fn test_smoke() {}
    pub fn helper() {}
    