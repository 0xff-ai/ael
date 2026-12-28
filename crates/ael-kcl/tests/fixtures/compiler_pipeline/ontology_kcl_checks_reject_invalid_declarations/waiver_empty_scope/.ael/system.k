import ael.change
change.Change("mig") {
title = "Fixture", statement = "Migrate."
rationale = "Why."
waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [], reason = "temp" }]
}
