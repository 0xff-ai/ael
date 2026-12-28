import ael
import ael.impl
import ael.ref


ael.Component("core") { title="Core", statement="Core" }
ael.Component("app") { title="App", statement="App", forbids=[ref.component(n) for n in ["core","hardhat","npm","sub","alias","forge","solmate","uni"]] }
impl.Bind(ref.component("core")) { code = [impl.glob("packages/core/**")] }
impl.Bind(ref.component("app")) { code = [impl.glob("packages/app/contracts/**"),impl.glob("src/core/**")] }
