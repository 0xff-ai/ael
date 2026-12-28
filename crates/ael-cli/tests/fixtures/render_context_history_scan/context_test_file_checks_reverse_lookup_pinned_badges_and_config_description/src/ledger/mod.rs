pub struct Ledger;

impl Ledger {
    pub fn transfer(&self, amount: u64) -> u64 {
        // @ael-label wal_barrier
        if amount == 0 {
            return 0;
        }
        amount
    }
}
