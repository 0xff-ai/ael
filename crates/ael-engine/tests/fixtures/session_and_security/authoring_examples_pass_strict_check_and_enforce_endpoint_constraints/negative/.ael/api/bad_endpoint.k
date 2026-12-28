import ael.ref
import ext

ext.Endpoint(ref.component("api"), "bad_put") {
    title = "Fixture", statement = "Missing idempotency header.", idempotent = True
}
