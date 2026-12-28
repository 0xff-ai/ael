import ael

ael.Term {
    title = "Customer"
    statement = "External billing account owner."
    avoid = ["client"]
}

ael.Term {
    title = "Client"
    statement = "Outbound HTTP transport handle."
    avoid = ["consumer", "caller"]
}
