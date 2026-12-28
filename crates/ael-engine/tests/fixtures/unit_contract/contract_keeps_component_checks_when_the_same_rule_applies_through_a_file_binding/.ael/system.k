import ael
import ael.impl
import ael.ref


ael.Component("modules") { title = "Modules", statement = "Runs extensions." }
impl.Bind(ref.component("modules")) { code = [impl.glob("src/**")] }
ael.Interface("abi") { title = "ABI", statement = "Loads modules.", mechanism = "plugin" }
impl.Bind(ref.interface("abi")) { code = [impl.file("src/module.h")] }
ael.Invariant("stable") {
    title = "Stable ABI", statement = "Older modules still load."
    scope = [ref.interface("abi"), ref.component("modules")]
}
impl.Bind(ref.invariant("stable")) { verifiers = [impl.file("tests/abi.rs")] }
