pub fn render() { let _ = quote! { ::hir_ty::next_solver::DbInterner }; }
pub fn opaque() { let _ = codegen! { if ok { use hir_ty::DbInterner; } }; }
use hir_ty::DbInterner;
