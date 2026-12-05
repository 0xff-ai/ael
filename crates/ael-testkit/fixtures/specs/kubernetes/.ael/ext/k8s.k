"""Kubernetes-specific AEL extensions and compile-time checks."""
import ael

schema Controller[slug: str](ael.Component):
    """A level-triggered Kubernetes control loop watching and converging API resources."""
    id = slug
    subtype: str = "controller"
    watches: [ael.StateRef]
    owns_resources: [ael.StateRef] = []

    check:
        len(watches) > 0, "a Kubernetes Controller must watch at least one State"

schema K8sResource[comp: ael.ComponentRef, slug: str](ael.State):
    """A versioned Kubernetes API resource stored in etcd with spec/status split."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    subtype: str = "k8s_resource"
    group_version: str
    namespaced: bool = True
    subresources: [str] = []

    check:
        len(group_version) > 0, "K8sResource must declare group_version"
