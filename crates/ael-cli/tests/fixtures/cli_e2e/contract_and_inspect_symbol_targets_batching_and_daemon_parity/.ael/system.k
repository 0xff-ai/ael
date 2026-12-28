import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Runs core work." }
ael.Requirement("valid") { title = "Valid", statement = "Inputs stay valid." }
ael.Invariant("safe") { title = "Safe", statement = "State stays safe.", scope = [ref.component("core")] }
ael.Decision("guard") { title = "Guard", statement = "Guard every entry.", rationale = "Safety.", affects = [ref.component("core")] }
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha", statement = "First operation."
    satisfies = [ref.requirement("valid")], preserves = [ref.invariant("safe")]
}
ael.Operation(ref.component("core"), "beta") {
    title = "Beta", statement = "Second operation."
    satisfies = [ref.requirement("valid")], preserves = [ref.invariant("safe")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("valid")) {
    verifiers = [impl.symbol("check_both", file = "src/lib.rs")]
    gaps = [impl.Gap { reason = "Empty inputs are untested." }]
}
impl.Bind(ref.component("core").operation("alpha")) { code = [impl.symbol("alpha", file = "src/lib.rs")] }
impl.Bind(ref.component("core").operation("beta")) { code = [impl.symbol("beta", file = "src/lib.rs")] }
