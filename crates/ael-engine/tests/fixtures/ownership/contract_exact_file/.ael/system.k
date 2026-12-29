import ael
import ael.impl

ael.Component("exact") {
    title = "Exact"
    statement = "Exact file owner."
    binds = [
        impl.Bind {
            code = [impl.File("src/exact.rs") {purpose = "Owned by exact file claim."}]
        }
    ]
}
