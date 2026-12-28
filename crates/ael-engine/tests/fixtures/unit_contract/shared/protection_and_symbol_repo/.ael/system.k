import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Runs core work." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
ael.Requirement("req_run") { title = "Run", statement = "Run executes safely." }
ael.Operation(ref.component("core"), "run") {
    title = "Run", statement = "Execute core work."
    satisfies = [ref.requirement("req_run")]
}
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.requirement("req_run")) { verifiers = [impl.symbol("pinned_one", file = "tests/pinned.rs")] }
ael.Invariant("whole_a") { title = "Whole A", statement = "Check A.", scope = [ref.component("core")] }
ael.Invariant("whole_b") { title = "Whole B", statement = "Check B.", scope = [ref.component("core")] }
ael.Invariant("whole_c") { title = "Whole C", statement = "Check C.", scope = [ref.component("core")] }
ael.Invariant("whole_d") { title = "Whole D", statement = "Check D.", scope = [ref.component("core")] }
impl.Bind(ref.invariant("whole_a")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_b")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_c")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_d")) { verifiers = [impl.file("tests/whole.rs")] }
ael.Invariant("pinned") { title = "Pinned", statement = "Pinned check.", scope = [ref.component("core")] }
impl.Bind(ref.invariant("pinned")) {
    verifiers = [
        impl.symbol("pinned_one", "tests/pinned.rs")
        impl.symbol("pinned_two", "tests/pinned.rs")
    ]
}
