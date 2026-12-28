import ael
import ael.impl
import ael.ref

ael.Component("caller") { title="Fixture", statement="Caller.", forbids=[ref.component("runtime"),ref.component("types")] }
ael.Component("gateway") { title="Fixture", statement="Gateway." }
ael.Component("runtime") { title="Fixture", statement="Runtime." }
ael.Component("types") { title="Fixture", statement="Types." }
impl.Bind(ref.component("caller")) { code = [impl.glob("app/**")] }
impl.Bind(ref.component("gateway")) { code = [impl.glob("gateway/**")] }
impl.Bind(ref.component("runtime")) { code = [impl.glob("packages/pkg/runtime.ts")] }
impl.Bind(ref.component("types")) { code = [impl.glob("packages/pkg/types.d.ts")] }