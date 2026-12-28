import ael
import ael.impl
import ael.ref

ael.Component("engine") { title="Engine", statement="Simulation engine." }
ael.Component("client") { title="Client", statement="Game client.", forbids=[ref.component("engine")] }
impl.Bind(ref.component("engine")) { code = [impl.glob("packages/engine/src/**")] }
impl.Bind(ref.component("client")) { code = [impl.glob("apps/game/src/**")] }