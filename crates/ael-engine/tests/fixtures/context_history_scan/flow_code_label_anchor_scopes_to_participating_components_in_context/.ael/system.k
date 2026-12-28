import ael
import ael.impl
import ael.ref


ael.Component("cart") { title = "Cart", statement = "Cart." }
ael.Component("billing") { title = "Billing", statement = "Billing." }
ael.Component("admin") { title = "Admin", statement = "Unrelated admin." }
ael.Operation(ref.component("cart"), "start") { title = "Start", statement = "Start." }
ael.Operation(ref.component("billing"), "charge") { title = "Charge", statement = "Charge." }
ael.Flow("checkout") {
    title = "Checkout", statement = "Checkout flow."
    mode = "pipeline"
    trigger = "User checks out."
    steps = [
        ref.component("cart").operation("start")
        ref.component("billing").operation("charge")
    ]
}
impl.Bind(ref.component("cart")) { code = [impl.glob("src/cart.rs"), impl.file("src/lib.rs")] }
impl.Bind(ref.component("billing")) { code = [impl.glob("src/billing.rs")] }
impl.Bind(ref.component("admin")) { code = [impl.glob("src/admin.rs")] }
impl.Bind(ref.flow("checkout")) { code = [impl.label("tx")] }
