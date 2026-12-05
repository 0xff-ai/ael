"""Payment-domain AEL extensions and compile-time safety checks."""
import ael

schema PaymentEndpoint[comp: ael.ComponentRef, slug: str](ael.Operation):
    """External or internal money-moving API endpoint with mandatory idempotency checks."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype: str = "payment_endpoint"
    idempotency_key: bool = True
    pci_scope: bool = False

    check:
        len(writes) == 0 or idempotency_key, "mutating payment endpoints MUST enforce idempotency_key"
