import ael
import ael.impl
import ael.ref

ael.Component("parent") { title = "Parent", statement = "Enclosing subsystem." }
ael.Component("secret") {
    title = "Secret"
    statement = "Private child component."
    parent = ref.component("parent")
    visibility = "internal"
}
ael.Component("caller") {
    title = "Caller"
    statement = "Outside caller."
    uses = [ref.component("secret")]
}
