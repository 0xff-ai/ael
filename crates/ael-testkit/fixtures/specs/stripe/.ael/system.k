"""Stripe-Style Payments & Ledger — Intent, Architecture, Behavior, and Reasoning."""
import ael
import ael.impl
import ael.ref
import ext
import packs.security as security

# --- Intent & Guarantees ---

ael.Requirement("exactly_once_charge") {
    title = "Exactly once charge"
    statement = "Client retries after network timeouts never double-charge a customer for the same PaymentIntent."
}

ael.Requirement("balanced_ledger") {
    title = "Balanced ledger"
    statement = "Every authorized, captured, refunded, and settled dollar is tracked in an immutable double-entry ledger."
}

ael.Requirement("pci_isolation") {
    title = "PCI isolation"
    statement = "Raw cardholder data (PAN/CVC) is confined to the isolated PCI card vault and replaced with opaque tokens elsewhere."
}

ael.Requirement("bounded_confirm_latency") {
    title = "Bounded confirm latency"
    statement = "Payment confirmation completes within interactive checkout latency SLOs under peak load."
    bounds = [
        ael.Bound { measure = ref.measure("confirm_p99_ms"), op = "<=", limit = 400, workload = "peak" }
    ]
}

ael.Constraint("card_networks_not_rollbackable") {
    category = "platform"
    title = "Card networks not rollbackable"
    statement = "External card-network authorizations cannot participate in local DB two-phase commit; crashes require async reversal or reconciliation."
    scope = [ref.component("payment_intents"), ref.component("card_network")]
}

ael.Constraint("no_raw_pan_outside_vault") {
    category = "security"
    title = "No raw PAN outside vault"
    statement = "No log, database table, or service outside card_vault may store or inspect raw card numbers."
    scope = [ref.component("card_vault"), ref.component("api_gateway"), ref.component("payment_intents"), ref.component("ledger")]
}

ael.Invariant("zero_sum_double_entry") {
    category = "safety"
    title = "Zero sum double entry"
    statement = "For every committed ledger journal entry, the sum of debits equals the sum of credits per currency; entries are append-only."
    scope = [ref.component("ledger"), ref.component("ledger").state("ledger_entries")]
}

ael.Invariant("idempotent_retry_safety") {
    category = "consistency"
    title = "Idempotent retry safety"
    statement = "Replaying a request with the same (merchant, Idempotency-Key) within TTL returns the exact prior outcome without re-executing side effects."
    scope = [ref.component("api_gateway"), ref.component("api_gateway").state("idempotency_store"), ref.component("payment_intents").operation("confirm_payment_intent"), ref.component("payment_intents").operation("refund_payment")]
    when = [ael.ConfigGate { config = ref.component("api_gateway").config("idempotency_ttl_hours"), any_of = ["24"] }]
}

ael.Invariant("pan_never_leaves_pci_zone") {
    category = "security"
    title = "PAN never leaves PCI zone"
    statement = "Only components with privilege == privileged inside card_vault decrypt PANs; all other components exchange pm_* tokens."
    scope = [ref.component("card_vault"), ref.component("card_vault").state("tokenized_cards")]
}

ael.Invariant("authenticated_payment_request") {
    category = "security"
    title = "Authenticated payment request"
    statement = "Public payment requests authenticate the merchant API key and validate payload schema and pm_* tokens before mutating state."
    scope = [
        ref.component("api_gateway")
        ref.component("payment_intents").operation("confirm_payment_intent")
        ref.component("payment_intents").operation("refund_payment")
    ]
}

ael.Measure("confirm_p99_ms") {
    unit = "ms"
    scope = [ref.component("payment_intents")]
    title = "Confirm p99 ms"
    statement = "End-to-end p99 latency of confirm_payment_intent including idempotency locking, card_vault authorization, and ledger posting."
}

# --- Components, Interfaces & State ---

ael.Component("card_network") {
    external = True
    runtime = "external_acquirer_network"
    title = "Card network"
    statement = "External Visa/Mastercard/acquirer networks executing card authorizations and T+1 clearing files."
    implements = [ref.interface("iso8583_acquirer")]
}

ael.Component("api_gateway") {
    title = "API gateway"
    statement = "Public HTTPS edge handling API auth, version pinning, rate limits, and atomic Idempotency-Key locking."
    runtime = "edge_service"
    uses = [ref.component("payment_intents")]
    forbids = [ref.component("card_vault"), ref.component("ledger")]
    implements = [ref.interface("public_payments_api")]
    preserves = [ref.invariant("idempotent_retry_safety")]
}

ael.Component("card_vault") {
    title = "Card vault"
    statement = "Isolated PCI-DSS tokenization vault encrypting raw PANs and signing outbound acquirer messages."
    runtime = "pci_isolated_enclave"
    uses = [ref.component("card_network")]
    forbids = [ref.component("api_gateway"), ref.component("ledger")]
    consumes = [ref.interface("iso8583_acquirer")]
    satisfies = [ref.requirement("pci_isolation")]
    preserves = [ref.invariant("pan_never_leaves_pci_zone")]
}

ael.Component("payment_intents") {
    title = "Payment intents"
    statement = "Orchestrates the PaymentIntent state machine, recovery checkpoints, and merchant webhook dispatch."
    runtime = "core_payments_service"
    uses = [ref.component("card_vault"), ref.component("ledger")]
    implements = [ref.interface("merchant_webhooks")]
    satisfies = [ref.requirement("exactly_once_charge"), ref.requirement("bounded_confirm_latency")]
    preserves = [ref.invariant("idempotent_retry_safety")]
}

ael.Component("ledger") {
    title = "Ledger"
    statement = "Immutable double-entry accounting ledger recording merchant balances, fees, reserves, and payouts."
    runtime = "ledger_service"
    forbids = [ref.component("card_network"), ref.component("card_vault")]
    satisfies = [ref.requirement("balanced_ledger")]
    preserves = [ref.invariant("zero_sum_double_entry")]
}

ael.Component("settlement") {
    title = "Settlement"
    statement = "Daily T+1/T+2 clearing-file ingestor reconciling internal ledger entries against bank settlement reports."
    runtime = "batch_reconciler"
    uses = [ref.component("ledger"), ref.component("card_network")]
    satisfies = [ref.requirement("balanced_ledger")]
    preserves = [ref.invariant("zero_sum_double_entry")]
}

ael.Interface("public_payments_api") {
    mechanism = "api"
    title = "Public payments API"
    statement = "Version-pinned public HTTPS REST API requiring Idempotency-Key on mutating payment operations."
    compatibility = "Backward-compatible via per-account API version transforms."
    preserves = [ref.invariant("idempotent_retry_safety")]
}

ael.Interface("iso8583_acquirer") {
    mechanism = "wire"
    title = "Iso8583 acquirer"
    statement = "External card-network authorization, capture, and reversal messaging protocol."
    delivery = "at-most-once best effort; timeouts leave authorization state ambiguous until reversal/settlement"
}

ael.Interface("merchant_webhooks") {
    mechanism = "stream"
    title = "Merchant webhooks"
    statement = "Signed asynchronous event delivery notifying merchants of payment_intent.* transitions."
    delivery = "at-least-once with exponential backoff; merchants deduplicate by event.id"
}

ael.State(ref.component("api_gateway"), "idempotency_store") {
    access = "shared_write"
    form = "store"
    persistence = "replicated"
    title = "Idempotency store"
    statement = "Atomic lock + recovery-point record keyed by (merchant_id, idempotency_key) storing request hash and cached response."
    preserves = [ref.invariant("idempotent_retry_safety")]
}

ael.State(ref.component("payment_intents"), "payment_intent") {
    form = "store"
    persistence = "replicated"
    title = "Payment intent"
    statement = "Authoritative lifecycle record for a single customer payment attempt."
    phases = ["requires_payment_method", "requires_confirmation", "processing", "succeeded", "canceled"]
    transitions = [
        ael.Transition { from = "requires_confirmation", to = "processing", via = [ref.component("payment_intents").operation("confirm_payment_intent")] }
        ael.Transition { from = "processing", to = "succeeded", via = [ref.component("payment_intents").operation("confirm_payment_intent")], condition = "acquirer approved & ledger posted" }
        ael.Transition { from = "processing", to = "requires_payment_method", via = [ref.component("payment_intents").operation("confirm_payment_intent")], condition = "acquirer declined" }
    ]
}

ael.State(ref.component("ledger"), "ledger_entries") {
    access = "shared_write"
    form = "log"
    persistence = "replicated"
    title = "Ledger entries"
    statement = "Append-only double-entry journal postings (adjustments are reversing entries, never in-place edits)."
    preserves = [ref.invariant("zero_sum_double_entry")]
}

ael.State(ref.component("card_vault"), "tokenized_cards") {
    access = "shared_read"
    form = "store"
    persistence = "replicated"
    title = "Tokenized cards"
    statement = "HSM-encrypted PAN records mapped to opaque pm_* tokens inside the PCI zone."
    preserves = [ref.invariant("pan_never_leaves_pci_zone")]
}

# --- Operations, Flows, Config & Active Reasoning ---

ext.PaymentEndpoint(ref.component("payment_intents"), "confirm_payment_intent") {
    interface = ref.interface("public_payments_api")
    idempotency_key = True
    pci_scope = False
    title = "Confirm payment intent"
    statement = "Attempt authorization (and optional immediate capture) for a PaymentIntent using a tokenized payment method."
    reads = [ref.component("api_gateway").state("idempotency_store"), ref.component("payment_intents").state("payment_intent"), ref.component("card_vault").state("tokenized_cards")]
    writes = [ref.component("api_gateway").state("idempotency_store"), ref.component("payment_intents").state("payment_intent"), ref.component("ledger").state("ledger_entries")]
    pre = ["idempotency lock acquired atomically", "payment_intent is in requires_confirmation state"]
    post = ["ledger posted iff acquirer authorized", "cached response persisted atomically with recovery point"]
    errors = {
        IdempotencyMismatch = "400: same key reused with different request parameters"
        ConcurrentRequest = "409: in-flight request holds idempotency lock; retry safely"
        CardDeclined = "402: acquirer declined; intent transitions back to requires_payment_method"
        AcquirerTimeout = "504: outcome ambiguous; recovery checkpoint queues async reversal/status inquiry"
    }
    when = [
        ael.ConfigGate { config = ref.component("payment_intents").config("capture_method"), any_of = ["automatic", "manual"] }
        ael.ConfigGate { config = ref.component("api_gateway").config("idempotency_ttl_hours"), any_of = ["24"] }
    ]
    satisfies = [ref.requirement("exactly_once_charge"), ref.requirement("balanced_ledger"), ref.requirement("bounded_confirm_latency")]
    preserves = [ref.invariant("idempotent_retry_safety"), ref.invariant("zero_sum_double_entry"), ref.invariant("pan_never_leaves_pci_zone")]
}

ext.PaymentEndpoint(ref.component("payment_intents"), "refund_payment") {
    interface = ref.interface("public_payments_api")
    idempotency_key = True
    pci_scope = False
    title = "Refund payment"
    statement = "Issue a full or partial refund against a succeeded PaymentIntent and append reversing ledger entries."
    reads = [ref.component("api_gateway").state("idempotency_store"), ref.component("payment_intents").state("payment_intent"), ref.component("ledger").state("ledger_entries")]
    writes = [ref.component("api_gateway").state("idempotency_store"), ref.component("ledger").state("ledger_entries")]
    pre = ["payment_intent is succeeded", "refund amount <= remaining unrefunded amount"]
    post = ["reversing double-entry journal posted to state.ledger_entries"]
    errors = {
        ExceedsChargeAmount = "400: refund exceeds remaining captured balance"
        ConcurrentRequest = "409: idempotency lock held by in-flight retry"
    }
    satisfies = [ref.requirement("balanced_ledger")]
    preserves = [ref.invariant("idempotent_retry_safety"), ref.invariant("zero_sum_double_entry")]
}

ael.Operation(ref.component("ledger"), "post_ledger_journal") {
    title = "Post ledger journal"
    statement = "Atomically append a balanced set of debit/credit postings to the immutable ledger."
    writes = [ref.component("ledger").state("ledger_entries")]
    pre = ["sum(debits) == sum(credits) per currency", "unique external_ref_id"]
    post = ["immutable journal committed durably"]
    errors = {
        UnbalancedJournal = "reject: violates invariant.zero_sum_double_entry"
        DuplicatePosting = "return existing journal idempotently"
    }
    preserves = [ref.invariant("zero_sum_double_entry")]
}

ael.Flow("charge_with_recovery_points") {
    mode = "pipeline"
    title = "Charge with recovery points"
    statement = "Idempotent payment confirmation pipeline across PCI card_vault authorization, ledger posting, and webhook dispatch."
    trigger = ref.component("payment_intents").operation("confirm_payment_intent")
    steps = [
        ref.component("payment_intents").operation("confirm_payment_intent")
        ael.Step(ref.component("card_vault")) {
            action = "Detokenizes PAN inside PCI enclave and authorizes via external card_network."
        }
        ref.component("ledger").operation("post_ledger_journal")
        ael.Step(ref.component("api_gateway")) {
            action = "Persists cached idempotency response and enqueues merchant webhook."
        }
    ]
    preserves = [ref.invariant("idempotent_retry_safety"), ref.invariant("zero_sum_double_entry"), ref.invariant("pan_never_leaves_pci_zone")]
}

ael.Flow("t_plus_1_settlement_reconcile") {
    mode = "reconcile"
    title = "T plus 1 settlement reconcile"
    statement = "Daily clearing-file reconciliation matching bank settlement records against immutable ledger entries."
    trigger = "schedule: daily clearing & settlement file arrival from card_network"
    watches = [ref.component("ledger").state("ledger_entries")]
    steps = [
        "1. settlement ingests authoritative bank clearing/settlement file"
        "2. match every settled line item against state.ledger_entries"
        "3. flag discrepancies (orphan auths, silent timeouts, fee mismatches) and post adjustment entries"
    ]
    preserves = [ref.invariant("zero_sum_double_entry")]
}

ael.Config(ref.component("api_gateway"), "idempotency_ttl_hours") {
    values = ["24"]
    default = "24"
    title = "Idempotency TTL hours"
    statement = "Retention window during which duplicate Idempotency-Key requests return cached responses."
}

ael.Config(ref.component("payment_intents"), "capture_method") {
    values = ["automatic", "manual"]
    default = "automatic"
    title = "Capture method"
    statement = "Controls whether confirmation captures funds immediately or places a temporary authorization hold."
}

ael.Decision("atomic_phases_with_recovery_points") {
    title = "Atomic phases with recovery points"
    statement = "Split confirm_payment_intent into short local DB transactions separated by persisted recovery points around external card_network RPCs."
    rationale = "Avoids holding DB transactions open across slow/unreliable external network calls while enabling safe idempotent retry resumption."
    rejected_alternatives = {
        single_db_tx_around_acquirer = "Exhausts DB connection pools during acquirer latency spikes and still cannot roll back external network charges."
    }
    motivated_by = [
        ref.requirement("exactly_once_charge")
        ref.tradeoff("recovery_point_durability_vs_confirm_latency")
    ]
    governs = [ref.component("payment_intents").operation("confirm_payment_intent"), ref.component("api_gateway").state("idempotency_store")]
    assumes = [ref.assumption("acquirer_supports_reversal"), ref.assumption("settlement_files_authoritative")]
}

ael.Tradeoff("recovery_point_durability_vs_confirm_latency") {
    title = "Recovery point durability vs confirm latency"
    statement = "Persisting synchronous recovery points before and after external card_network RPCs trades critical-path confirmation latency for crash-safe idempotency."
    rationale = "Double-charging or losing ledger consistency on mid-flight crashes is far costlier than additional local DB recovery-point writes."
    via = [
        ref.component("payment_intents").operation("confirm_payment_intent")
        ref.component("api_gateway").state("idempotency_store")
    ]
    sides = [
        ael.TradeoffSide {
            item = ref.requirement("exactly_once_charge")
            direction = "improves"
            explanation = "Persisted recovery points guarantee safe retry resumption without duplicating acquirer charges or holding DB locks across external RPCs."
        }
        ael.TradeoffSide {
            item = ref.requirement("bounded_confirm_latency")
            direction = "degrades"
            explanation = "Adds synchronous local DB recovery-point writes on the critical path of every confirm_payment_intent call."
            measures = [ref.measure("confirm_p99_ms")]
        }
    ]
}

ael.Assumption("acquirer_supports_reversal") {
    title = "Acquirer supports reversal"
    statement = "Acquirer networks honor idempotent reversal messages when an authorization RPC times out ambiguously."
    if_broken = "Customer sees a pending hold until automatic authorization expiry or T+1 settlement reconciliation."
}

ael.Assumption("settlement_files_authoritative") {
    title = "Settlement files authoritative"
    statement = "T+1/T+2 bank clearing files reflect final ground truth of settled funds."
    if_broken = "Ledger balances diverge from actual bank accounts until manual exception handling."
}

ael.Assumption("merchants_handle_unordered_webhooks") {
    title = "Merchants handle unordered webhooks"
    statement = "Merchant webhook consumers tolerate at-least-once, out-of-order delivery of payment_intent events."
    if_broken = "Consumers assuming strict causal ordering drop or misapply payment state updates."
}

# --- Implementation Bindings ---

impl.Bind(ref.invariant("zero_sum_double_entry")) {
    verified_by = [impl.symbol("ledger_tests::double_entry_conservation")]
}

impl.Bind(ref.invariant("idempotent_retry_safety")) {
    verified_by = [impl.symbol("idempotency_tests::idempotency_race")]
}

impl.Bind(ref.invariant("pan_never_leaves_pci_zone")) {
    verified_by = [impl.symbol("pci_audit_tests::pci_boundary_audit")]
}

impl.Bind(ref.invariant("authenticated_payment_request")) {
    verified_by = [impl.symbol("auth_tests::rejects_unauthenticated_payment")]
}

impl.Bind(ref.measure("confirm_p99_ms")) {
    verified_by = [impl.symbol("latency_benches::bench_confirm_p99_peak")]
}

impl.Bind(ref.component("payment_intents").operation("confirm_payment_intent")) {
    code = [impl.symbol("payment_intents::confirm")]
}

impl.Bind(ref.component("payment_intents").operation("refund_payment")) {
    code = [impl.symbol("payment_intents::refund")]
}

impl.Bind(ref.component("ledger").operation("post_ledger_journal")) {
    code = [impl.symbol("ledger::post_journal")]
}

# --- Security Pack Bindings ---

security.Label(ref.interface("public_payments_api")) {
    integrity = "untrusted"
    confidentiality = "public"
}

security.Label(ref.component("card_network")) {
    privilege = "untrusted"
}

security.Label(ref.component("card_vault")) {
    privilege = "privileged"
}

security.Label(ref.component("card_vault").state("tokenized_cards")) {
    confidentiality = "secret"
}

security.Label(ref.component("ledger").state("ledger_entries")) {
    integrity = "validated"
}

security.Label(ref.component("payment_intents").operation("confirm_payment_intent")) {
    sanitizes = [ref.invariant("authenticated_payment_request")]
}

security.Label(ref.component("payment_intents").operation("refund_payment")) {
    sanitizes = [ref.invariant("authenticated_payment_request")]
}
