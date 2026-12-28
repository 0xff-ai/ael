import ael
import ael.impl
import ael.ref


ael.Component("core") { title="Vault", statement="Vault", forbids=[ref.component("app"),ref.component("forge")] }
ael.Component("app") { title="App", statement="App", forbids=[ref.component("oz")] }
ael.Component("oz") { title="Oz", statement="Contracts", external=True }
ael.Component("forge") { title="Forge", statement="Test", external=True }
ael.Operation(ref.component("core"),"deposit") { title="Deposit", statement="Deposit", preserves=[ref.invariant("owner")] }
ael.Invariant("owner") { title="Owner", category="safety", statement="Owner only", scope=[ref.component("core").operation("deposit")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("oz")) { code = [impl.package("@openzeppelin/contracts")] }
impl.Bind(ref.component("forge")) { code = [impl.package("forge-std")] }
impl.Bind(ref.component("core").operation("deposit")) {
    code=[impl.symbol(name,file="src/core/Vault.sol") for name in ["Vault::deposit","Vault.deposit","Vault::onlyOwner","Vault::Deposit"]]
}
impl.Bind(ref.invariant("owner")) { verifiers=[impl.symbol("VaultTest::test_Deposit",file="test/Vault.t.sol")] }
