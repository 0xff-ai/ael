import ael.change
import ael.ref
change.Change("handle") {
 title="Handle", statement="Migrate the method.", base="HEAD", rationale="Widen the argument."
 waivers=[change.Waiver { rule="drift/signature-changed", scope=[ref.component("api").operation("call")], reason="Accept the wider argument." }]
}