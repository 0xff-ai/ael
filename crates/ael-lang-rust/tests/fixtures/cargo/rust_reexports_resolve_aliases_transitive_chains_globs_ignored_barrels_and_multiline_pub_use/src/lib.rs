pub struct Shadowed;
pub use {
    batch::WriteBatch as OwnedBatch,
    journal::writer::PersistMode,
    tx::SingleWriterTxDatabase,
};
pub use deep::mid::DeepSecret;
pub use glob_src::*;
pub use priv_facade::PrivHopSecret;
pub use external_crate::Slice as ExtSlice;
pub use cycle_a::CycleA;
pub mod cfg_mod { pub use external_crate::InlineExt; }