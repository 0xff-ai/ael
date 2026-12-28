import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Core." }
impl.Bind(ref.component("core")) {
    code = [impl.file(".ael/sub/../../secret"), impl.file(".ael/.gen/secret"),
            impl.file(".ael//system.k"), impl.file(".ael/link"), impl.file(".ael/dir/secret")]
}
