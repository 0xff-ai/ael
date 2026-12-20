import ael
import ael.impl
import ael.ref

ael.Assumption("single_writer") {
    title = "Single writer"
    statement = "Only one writer runs."
    if_broken = "Concurrent writes corrupt state."
    status = "challenged"
}
