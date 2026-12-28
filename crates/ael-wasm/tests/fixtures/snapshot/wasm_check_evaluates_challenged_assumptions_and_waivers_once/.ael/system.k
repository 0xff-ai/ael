import ael

ael.Component("core") { title = "Core", statement = "Core service." }
ael.Assumption("addressed") {
    title = "Addressed", statement = "Single-node clock."
    if_broken = "Clock skew breaks ordering.", status = "challenged"
}
ael.Assumption("unaddressed") {
    title = "Unaddressed", statement = "Disk never stalls."
    if_broken = "Tail latency spikes.", status = "challenged"
}
