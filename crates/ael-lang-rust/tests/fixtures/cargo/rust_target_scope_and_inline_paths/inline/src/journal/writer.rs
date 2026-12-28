#[cfg(all(unix, any(test, feature = "runtime")))]
use crate::tx::Secret as RuntimeSecret;
pub(in crate::tx) fn vis_only() {}
macro_rules! mk { () => { $crate::tx::Secret }; }
pub fn prod(x: crate::tx::Mode) {
    use crate::tx::Secret;
    let _ = crate::allowed::Allowed::<crate::tx::Secret>::new();
    let _ = <() as crate::tx::TxTrait>::f;
    let _ = matches!(x, crate::tx::Mode::A);
    let _ = stringify!(crate::tx::Secret);
    assert_eq!(stringify!(crate::tx::Secret), "crate::tx::Secret");
    let _ = u8::MAX;
}
#[cfg(any(test, all(test, unix)))]
use crate::tx::Secret as DeadTestOnly;
#[test]
fn test_only() { let _ = std::mem::size_of::<crate::tx::Secret>(); }
#[cfg(test)]
mod tests { fn helper() { let _ = std::mem::size_of::<crate::tx::Secret>(); } }
