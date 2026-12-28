pub fn commit(skip_wal: bool) -> i32 {
    let _ = skip_wal;
    // @ael-label wal_fsync_barrier
    // extra comment
    write_wal();
    fsync_wal();
    1
}

pub fn helper() -> i32 { 42 }
fn write_wal() {}
fn fsync_wal() {}
