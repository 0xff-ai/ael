import ael

ael.System {
    title = "Gorilla Mux"
    statement = "HTTP request router and URL matcher."
    description = "Matches incoming requests and builds URLs in reverse."
}

ael.Term {
    title = "Reverse routing"
    statement = "Building a concrete URL path from a named route."
    avoid = ["URL formatting"]
}
