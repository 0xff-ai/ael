import ael
import ael.impl
import ael.ref

ael.Component("journal") { title = "Fixture", statement = "WAL writer." }
impl.Bind(ref.component("journal")) { code = [impl.glob("src/journal/**")] }

ael.Component("other") { title = "Fixture", statement = "Other." }
impl.Bind(ref.component("other")) { code = [impl.glob("src/other/**")] }

ael.Operation(ref.component("journal"), "append") {
    title = "Fixture", statement = "Appends a batch."
    effects = ael.EffectSpec { forbids = ["unsafe"] }
}
impl.Bind(ref.component("journal").operation("append")) {
    code = [impl.symbol("journal::writer::append")]
    verifiers = [impl.symbol("tests::suite::chk_11")]
}

ael.Invariant("wal_durable") {
    category = "safety"
    scope = [ref.component("journal")]
    title = "Fixture", statement = "Durable WAL ordering."
}
impl.Bind(ref.invariant("wal_durable")) {
    verifiers = [
        impl.symbol("tests::suite::chk_00"),
        impl.symbol("tests::suite::chk_01"),
        impl.symbol("tests::suite::chk_02"),
        impl.symbol("tests::suite::chk_03"),
        impl.symbol("tests::suite::chk_04"),
        impl.symbol("tests::suite::chk_05"),
        impl.symbol("tests::suite::chk_06"),
        impl.symbol("tests::suite::chk_07"),
        impl.symbol("tests::suite::chk_08"),
        impl.symbol("tests::suite::chk_09"),
        impl.symbol("tests::suite::chk_10"),
    ]
}

ael.Flow("write_path") {
    mode = "pipeline"
    title = "Fixture", statement = "Main write pipeline."
    steps = [ref.component("journal").operation("append")]
    effects = ael.EffectSpec { forbids = ["io"] }
}
