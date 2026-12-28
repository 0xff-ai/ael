import ael
import ael.impl
import ael.ref


ael.Component("caller") {
    title = "Caller", statement = "Caller."
    forbids = [ael.Forbid(ref.component("private")) {reason = "Rank", allow_explicit_type_only_imports = True}]
}
ael.Component("strict") {title = "Strict", statement = "Strict.", forbids = [ref.component("private")]}
ael.Component("private") {title = "Private", statement = "Private."}
ael.Component("allowed") {title = "Allowed", statement = "Allowed."}
impl.Bind(ref.component("caller")) {code = [impl.glob("app/**")]}
impl.Bind(ref.component("strict")) {code = [impl.glob("strict/**")]}
impl.Bind(ref.component("private")) {code = [impl.glob("private/**")]}
impl.Bind(ref.component("allowed")) {code = [impl.glob("allowed/**")]}
