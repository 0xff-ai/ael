import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Core.", forbids = [ref.component("cli")] }
ael.Component("cli") { title = "Cli", statement = "Cli." }
impl.Bind(ref.component("core")) { code = [impl.file("src/[core]/owned.ts")] }
impl.Bind(ref.component("cli")) { code = [impl.file("src/cli.ts")] }

impl.Bind(ref.component("cli")) { code = [impl.glob("**/special.ts")] }