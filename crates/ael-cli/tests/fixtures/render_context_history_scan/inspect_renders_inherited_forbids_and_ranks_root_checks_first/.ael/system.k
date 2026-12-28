import ael
import ael.impl
import ael.ref

ael.Component("net") { title = "Fixture", statement = "Network transport." }
impl.Bind(ref.component("net")) { code = [impl.glob("src/net/**")] }

ael.Component("storage") {
    title = "Fixture", statement = "Durable storage parent."
    forbids = [ael.Forbid(ref.component("net")) { reason = "Storage must stay offline." }]
}

ael.Component("writer") {
    parent = ref.component("storage")
    title = "Fixture", statement = "WAL writer child component."
    preserves = [ref.invariant("wal_order")]
}
ael.Operation(ref.component("writer"), "append") {
    title = "Fixture", statement = "Appends WAL entries."
    preserves = [ref.invariant("wal_order")]
}
impl.Bind(ref.component("writer").operation("append")) {
    code = [impl.symbol("writer::append")]
    verifiers = [impl.symbol("tests::writer_tests::zzz_writer_append_durable")]
}

ael.Invariant("wal_order") {
    category = "safety"
    title = "Fixture", statement = "WAL appends precede visibility."
    scope = [ref.component("writer"), ref.component("net")]
}
impl.Bind(ref.invariant("wal_order")) {
    verifiers = [impl.symbol("tests::peer_tests::aaa_peer_test_00"), impl.symbol("tests::peer_tests::aaa_peer_test_01"), impl.symbol("tests::peer_tests::aaa_peer_test_02"), impl.symbol("tests::peer_tests::aaa_peer_test_03"), impl.symbol("tests::peer_tests::aaa_peer_test_04"), impl.symbol("tests::peer_tests::aaa_peer_test_05"), impl.symbol("tests::peer_tests::aaa_peer_test_06"), impl.symbol("tests::peer_tests::aaa_peer_test_07"), impl.symbol("tests::peer_tests::aaa_peer_test_08"), impl.symbol("tests::peer_tests::aaa_peer_test_09"), impl.symbol("tests::peer_tests::aaa_peer_test_10"), impl.symbol("tests::peer_tests::aaa_peer_test_11"), ]
}
