import ael
import ael.impl
import ael.ref


ael.Invariant("buffer_size") {
title = "Fixture", statement = "Buffer sizes are stable."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("buffer_size")) {
verifiers = [
    impl.symbol("checks_buffer"),
    impl.file("src/middleware/jwt/jwt.test.ts")
]
}
