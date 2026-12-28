pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 2
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 42;
        }
        n
    }
}
