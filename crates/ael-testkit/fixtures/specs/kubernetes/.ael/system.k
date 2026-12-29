"""Kubernetes Control Plane — Intent, Architecture, Reconciliation Flows, and Reasoning."""
import ael
import ael.impl
import ael.ref
import ext
import packs.security as security

# --- Intent & Guarantees ---

ael.Requirement("declarative_convergence") {
    title = "Declarative convergence"
    statement = "Cluster state continuously converges toward declared desired specs despite node failures and missed events."
}

ael.Requirement("pluggable_node_runtime") {
    title = "Pluggable node runtime"
    statement = "Nodes support interchangeable container runtimes and network plugins without modifying core kubelet logic."
}

ael.Requirement("multi_tenant_isolation") {
    title = "Multi tenant isolation"
    statement = "API requests are authenticated, authorized (RBAC), and validated before mutating cluster state; workloads run sandboxed."
}

ael.Invariant("apiserver_only_etcd_writer") {
    category = "security"
    title = "kube-apiserver only etcd writer"
    statement = "Only kube-apiserver reads or writes etcd directly; all controllers, schedulers, and kubelets communicate solely through k8s_api."
    scope = [ref.Component("apiserver"), ref.Extern("etcd")]
}

ael.Invariant("level_triggered_reconcilers") {
    category = "liveness"
    title = "Level triggered reconcilers"
    statement = "Controllers reconcile observed state against current desired spec (level-triggered), never assuming every edge event is delivered."
    scope = [ref.Component("deployment_controller"), ref.Component("scheduler"), ref.Component("kubelet")]
}

ael.Invariant("optimistic_concurrency_rv") {
    category = "consistency"
    title = "Optimistic concurrency RV"
    statement = "Conflicting writes carrying a stale resourceVersion are rejected with 409 Conflict rather than silently overwriting newer state."
    scope = [ref.Component("apiserver"), ref.Component("apiserver").operation("resource_crud")]
}

ael.Invariant("watch_monotonic_rv") {
    category = "consistency"
    title = "Watch monotonic RV"
    statement = "Watch streams deliver resource updates in strictly monotonic resourceVersion order with no silent gaps (410 Gone if compacted)."
    scope = [ref.Component("apiserver"), ref.Component("controller_manager").state("informer_cache"), ref.Component("apiserver").operation("list_watch")]
    assumes = [ref.Assumption("etcd_quorum_available")]
}

ael.Invariant("pod_sandbox_isolation") {
    category = "security"
    title = "Pod sandbox isolation"
    statement = "Workloads run inside OS-isolated container sandboxes mediated by CRI; compromised pods cannot access host kubelet credentials."
    scope = [ref.Component("kubelet"), ref.Extern("container_runtime")]
}

# --- Components, Interfaces & State ---

ael.Extern("etcd") {
    runtime = "distributed_raft_cluster"
    title = "etcd"
    statement = "External Raft-backed MVCC key-value store serving as the sole durable backing store for cluster objects."
}

ael.Extern("container_runtime") {
    runtime = "sandboxed_node_runtime"
    title = "Container runtime"
    statement = "External OCI/CRI runtime (e.g. containerd, CRI-O) executing untrusted workload containers."
    implements = [ref.Interface("cri")]
}

ael.Component("apiserver") {
    title = "kube-apiserver"
    statement = "Stateless REST/Watch front door enforcing AuthN, AuthZ (RBAC), admission, schema validation, and etcd persistence."
    runtime = "control_plane_process"
    uses = [ref.Extern("etcd"), ref.Interface("admission_webhook")]
    implements = [ref.Interface("k8s_api")]
    satisfies = [ref.Requirement("multi_tenant_isolation")]
    preserves = [ref.Invariant("apiserver_only_etcd_writer"), ref.Invariant("optimistic_concurrency_rv"), ref.Invariant("watch_monotonic_rv")]
}

ael.Component("controller_manager") {
    title = "kube-controller-manager"
    statement = "Host binary running built-in control loops over shared informers."
    runtime = "control_plane_process"
    uses = [ref.Component("apiserver"), ref.Interface("k8s_api")]
    forbids = [ref.Extern("etcd")]
}

ext.Controller("deployment_controller") {
    parent = ref.Component("controller_manager")
    title = "Deployment controller"
    statement = "Reconciles Deployment specs into ReplicaSets and Pods via level-triggered control loops."
    runtime = "control_plane_goroutine"
    uses = [ref.Component("apiserver")]
    forbids = [ref.Extern("etcd")]
    watches = [ref.Component("apiserver").state("deployments"), ref.Component("apiserver").state("pods")]
    owns_resources = [ref.Component("apiserver").state("pods")]
    satisfies = [ref.Requirement("declarative_convergence")]
    preserves = [ref.Invariant("level_triggered_reconcilers")]
}

ext.Controller("scheduler") {
    title = "Scheduler"
    statement = "Assigns unscheduled Pods to feasible Nodes using Filter and Score plugins."
    runtime = "control_plane_process"
    uses = [ref.Component("apiserver")]
    forbids = [ref.Extern("etcd")]
    watches = [ref.Component("apiserver").state("pods")]
    satisfies = [ref.Requirement("declarative_convergence")]
    preserves = [ref.Invariant("level_triggered_reconcilers")]
}

ael.Component("kubelet") {
    title = "kubelet"
    statement = "Per-node agent reconciling assigned Pod specs into running containers via CRI and CNI."
    runtime = "node_agent_process"
    uses = [
        ref.Component("apiserver", purpose = "Watches assigned Pod specs and posts Node/Pod status updates.")
        ref.Extern("container_runtime", purpose = "Creates sandboxes, pulls images, and runs containers on the node.")
        ref.Interface("k8s_api")
        ref.Interface("cri")
        ref.Interface("cni")
    ]
    forbids = [
        ref.Extern("etcd", reason = "Only apiserver talks to etcd; kubelet reconciles strictly via k8s_api.")
    ]
    satisfies = [ref.Requirement("declarative_convergence"), ref.Requirement("pluggable_node_runtime")]
    preserves = [ref.Invariant("level_triggered_reconcilers"), ref.Invariant("pod_sandbox_isolation")]
}

ael.Interface("k8s_api") {
    mechanism = "api"
    title = "Kubernetes API"
    statement = "Versioned HTTP/Protobuf REST CRUD + chunked List-Watch streaming API keyed by Group/Version/Resource."
    compatibility = "Strict API deprecation policy across minor releases; hub/spoke version conversion."
    delivery = "monotonic resourceVersion watch stream; clients relist on 410 Gone"
    preserves = [ref.Invariant("optimistic_concurrency_rv"), ref.Invariant("watch_monotonic_rv")]
}

ael.Interface("cri") {
    mechanism = "plugin"
    title = "Cri"
    statement = "Container Runtime Interface (gRPC) decoupling kubelet from containerd/CRI-O."
    compatibility = "Versioned v1 gRPC contract."
    preserves = [ref.Invariant("pod_sandbox_isolation")]
}

ael.Interface("cni") {
    mechanism = "plugin"
    title = "Cni"
    statement = "Container Network Interface configuring per-pod network namespaces and IPAM."
}

ael.Interface("admission_webhook") {
    mechanism = "api"
    title = "Admission webhook"
    statement = "External HTTP mutating and validating webhooks invoked inline during apiserver write pipeline."
}

ext.K8sResource(ref.Component("apiserver"), "deployments") {
    group_version = "apps/v1"
    subresources = ["status", "scale"]
    title = "Deployments"
    statement = "Declarative desired replica count, pod template, and rollout strategy."
    guarantees = {
        durability = "An acknowledged write survives the loss of any minority of etcd members."
        isolation = "A reader sees complete objects, and a list shows all of them at one resourceVersion."
    }
}

ext.K8sResource(ref.Component("apiserver"), "pods") {
    access = "shared_write"
    group_version = "v1"
    subresources = ["status", "binding", "eviction"]
    title = "Pods"
    statement = "Smallest schedulable unit of one or more co-located containers."
    guarantees = {
        durability = "An acknowledged write survives the loss of any minority of etcd members."
        isolation = "A reader sees complete objects, and a list shows all of them at one resourceVersion."
    }
    phases = [
        ael.Phase("Pending")
        ael.Phase("Running")
        ael.Phase("Succeeded")
        ael.Phase("Failed")
        ael.Phase("Unknown") {statement = "The heartbeat of the node is lost."}
    ]
    transitions = [
        ael.Transition { from = ref.Phase("Pending"), to = ref.Phase("Running"), via = [ref.Component("scheduler").operation("bind_pod"), ref.Component("apiserver").operation("resource_crud")], condition = "scheduled and containers started" }
        ael.Transition { from = ref.Phase("Pending"), to = ref.Phase("Failed"), via = [ref.Component("apiserver").operation("resource_crud")] }
        ael.Transition { from = ref.Phase("Running"), to = ref.Phase("Succeeded"), via = [ref.Component("apiserver").operation("resource_crud")] }
        ael.Transition { from = ref.Phase("Running"), to = ref.Phase("Failed"), via = [ref.Component("apiserver").operation("resource_crud")] }
        ael.Transition { from = ref.Phase("Running"), to = ref.Phase("Unknown"), via = [ref.Component("apiserver").operation("resource_crud")], condition = "node heartbeat lost" }
    ]
}

ael.State(ref.Component("controller_manager"), "informer_cache") {
    access = "shared_read"
    derived_from = ref.Component("apiserver").state("pods")
    title = "Informer cache"
    statement = "Local in-memory Reflector/DeltaFIFO cache populated by List-Watch so controllers avoid hammering apiserver."
    description = "A watch keeps it up to date. It relists after 410 Gone and on a periodic resync."
    guarantees = {
        durability = "None. Lost when the process exits, and a restarted controller lists every object again."
        isolation = "A controller sees complete objects, but two reads can return objects from different resourceVersions."
        freshness = "Can be behind the API server by any amount of time. It catches up once the watch delivers the missing changes or the cache relists."
    }
    preserves = [ref.Invariant("watch_monotonic_rv")]
}

ael.State(ref.Component("kubelet"), "node_containers") {
    derived_from = ref.Component("apiserver").state("pods")
    title = "Node containers"
    statement = "Actual OS containers and sandboxes observed on a node via CRI."
    guarantees = {
        durability = "Containers keep running when the kubelet restarts. They stop when the node goes down."
        isolation = "The kubelet sees each container's current status, but a listing can mix containers observed at slightly different moments."
        freshness = "Differs from the assigned Pod specs until the kubelet's next successful sync, with no fixed limit."
    }
}

# --- Operations, Flows & Reasoning ---

ael.Operation(ref.Component("apiserver"), "resource_crud") {
    exposed_on = ref.Interface("k8s_api")
    title = "Resource crud"
    statement = "Generic write pipeline shared across all Kubernetes GVR resources."
    reads = [ref.Component("apiserver").state("deployments"), ref.Component("apiserver").state("pods")]
    writes = [ref.Component("apiserver").state("deployments"), ref.Component("apiserver").state("pods")]
    pre = ["AuthN succeeds", "RBAC AuthZ permits verb on GVR/namespace", "mutating & validating admission plugins pass"]
    post = ["etcd CAS commits atomically and advances global resourceVersion"]
    errors = {
        "401" = "unauthenticated request rejected"
        "403" = "RBAC or validating admission denied mutation"
        "409" = "stale resourceVersion conflict (caller must re-read and retry)"
    }
    preserves = [ref.Invariant("optimistic_concurrency_rv")]
}

ael.Operation(ref.Component("apiserver"), "list_watch") {
    exposed_on = ref.Interface("k8s_api")
    title = "List watch"
    statement = "Consistent initial List snapshot followed by monotonic Watch event stream."
    reads = [ref.Component("apiserver").state("deployments"), ref.Component("apiserver").state("pods")]
    errors = {
        "410" = "requested resourceVersion has been compacted in etcd; client must relist"
    }
    preserves = [ref.Invariant("watch_monotonic_rv")]
}

ael.Operation(ref.Component("scheduler"), "bind_pod") {
    exposed_on = ref.Interface("k8s_api")
    title = "Bind pod"
    statement = "Assign an unscheduled Pod to a chosen Node by writing its binding subresource."
    reads = [ref.Component("controller_manager").state("informer_cache")]
    writes = [ref.Component("apiserver").state("pods")]
    pre = ["pod.spec.nodeName is empty", "chosen node passes Filter & Score plugins"]
    post = ["pod.spec.nodeName is set immutably in apiserver"]
    errors = {
        "409" = "pod already bound or deleted concurrently"
    }
    preserves = [ref.Invariant("optimistic_concurrency_rv")]
}

ael.Flow("deployment_reconcile") {
    mode = "reconcile"
    title = "Deployment reconcile"
    statement = "Level-triggered reconciliation loop converging Deployment desired state with observed Pods."
    trigger = "watch: state.deployments | state.pods changes in state.informer_cache"
    watches = [ref.Component("apiserver").state("deployments"), ref.Component("apiserver").state("pods")]
    steps = [
        "1. enqueue owning Deployment key on workqueue (deduplicated)"
        "2. read desired Deployment spec and observed Pods from state.informer_cache"
        "3. compute diff (scale up/down or rolling update surge/unavailable bounds)"
        ref.Component("apiserver").operation("resource_crud")
    ]
    preserves = [ref.Invariant("optimistic_concurrency_rv")]
}

ael.Flow("kubelet_pod_sync") {
    mode = "reconcile"
    title = "kubelet pod sync"
    statement = "Node-level reconciliation loop syncing assigned Pod specs with CRI containers and CNI networking."
    trigger = "watch: Pods assigned to this node OR periodic housekeeping sync"
    watches = [ref.Component("apiserver").state("pods"), ref.Component("kubelet").state("node_containers")]
    steps = [
        "1. compare desired Pod spec against observed state.node_containers via CRI"
        "2. create/start pod sandbox (CRI + CNI) and containers as needed"
        "3. run liveness/readiness probes and report observed Pod status back to apiserver"
    ]
    preserves = [ref.Invariant("pod_sandbox_isolation")]
}

ael.Decision("watch_cache_in_apiserver") {
    title = "Watch cache in kube-apiserver"
    statement = "Serve List-Watch streams from an in-memory watch cache in apiserver backed by a single etcd watch."
    rationale = "Prevents hundreds of controllers and kubelets from overwhelming etcd with redundant watch streams."
    rejected_alternatives = {
        direct_etcd_watches = "Exhausts etcd memory and gRPC streams at >1,000 nodes."
    }
    affects = [ref.Component("apiserver"), ref.Component("apiserver").operation("list_watch"), ref.Component("controller_manager").state("informer_cache")]
    assumes = [ref.Assumption("etcd_quorum_available"), ref.Assumption("controllers_are_idempotent")]
}

ael.Assumption("etcd_quorum_available") {
    title = "etcd quorum available"
    statement = "A majority of etcd members (N/2 + 1) remain reachable for linearizable reads and writes."
    if_broken = "Control plane becomes read-only/stalled; running node workloads continue unaffected."
}

ael.Assumption("controllers_are_idempotent") {
    title = "Controllers are idempotent"
    statement = "Every controller tolerates stale informer_cache reads, duplicate deliveries, and restarts without duplicating resources."
    if_broken = "Controller restarts or 410 relists cause runaway pod creation or oscillation."
}

# --- Implementation Bindings ---

impl.Bind(ref.Invariant("apiserver_only_etcd_writer")) {
    gaps = [impl.Gap { reason = "No test is bound to this claim. The `forbids` entries on etcd catch an import, but a component that dials etcd without its client package would escape." }]
}

impl.Bind(ref.Invariant("optimistic_concurrency_rv")) {
    verifiers = [impl.Symbol("apply_test::TestOptimisticConcurrencyRV")]
}

impl.Bind(ref.Invariant("watch_monotonic_rv")) {
    verifiers = [impl.Symbol("cacher_test::TestWatchMonotonicRV")]
}

impl.Bind(ref.Invariant("pod_sandbox_isolation")) {
    verifiers = [impl.Symbol("security_context_test::TestPodSandboxIsolation")]
}

impl.Bind(ref.Component("apiserver").operation("resource_crud")) {
    code = [
        impl.Symbol("handlers::CreateResource")
        impl.Symbol("handlers::UpdateResource")
        impl.Symbol("handlers::PatchResource")
        impl.Symbol("handlers::DeleteResource")
    ]
}

impl.Bind(ref.Component("apiserver").operation("list_watch")) {
    code = [
        impl.Symbol("cacher::Cacher::GetList")
        impl.Symbol("cacher::Cacher::Watch")
    ]
}

impl.Bind(ref.Component("scheduler").operation("bind_pod")) {
    code = [impl.Symbol("scheduler::Scheduler::bind")]
}

# --- Security Pack Bindings ---

security.Label(ref.Extern("etcd")) {
    privilege = "privileged"
}

security.Label(ref.Extern("container_runtime")) {
    privilege = "untrusted"
}

security.Label(ref.Component("apiserver")) {
    privilege = "privileged"
}

security.Label(ref.Component("kubelet")) {
    privilege = "privileged"
}
