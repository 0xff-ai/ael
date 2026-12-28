import ael
import ael.impl
import ael.ref

ael.Component("server") {
    title = "Server"
    statement = "Serves commands."
}

ael.Invariant("purposed_tcl") {
    title = "Purposed Tcl"
    statement = "Expired keys disappear before reads."
    scope = [ref.component("server")]
}

ael.Invariant("unpurposed_tcl") {
    title = "Unpurposed Tcl"
    statement = "Replica DEL propagates on expiry."
    scope = [ref.component("server")]
}

ael.Invariant("purposed_c") {
    title = "Purposed C"
    statement = "C unit suite checks timer wheel bounds."
    scope = [ref.component("server")]
}

impl.Bind(ref.component("server")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.invariant("purposed_tcl")) {
    verifiers = [impl.file("tests/unit/expire.tcl", purpose = "Asserts GET returns nil after PEXPIRE elapses.")]
}

impl.Bind(ref.invariant("unpurposed_tcl")) {
    verifiers = [impl.file("tests/unit/raw.tcl")]
}

impl.Bind(ref.invariant("purposed_c")) {
    verifiers = [impl.file("tests/unit/ast_suite.c", purpose = "Runs all timer wheel assertions.")]
}
