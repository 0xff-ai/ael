use ael_ast::{ImportRef, SymbolIndex};
use ael_testkit::TestRepo;

#[test]
fn explicit_star_type_reexports_are_classified() {
    for source in [
        "export type * from './target';",
        "export type * as Types from './target';",
        "export /* why */ type /* boundary */ * from './target';",
    ] {
        let repo = TestRepo::new();
        repo.write("app.ts", source).write(
            "target.ts",
            "export type Secret = string; export const value = 1;",
        );
        let index = SymbolIndex::build(repo.root(), &[]);
        let span = index.file_imports("app.ts").next().unwrap();
        assert!(
            matches!(
                span.import_ref(),
                Some(ImportRef::TypeScriptPath {
                    explicit_type_only: true,
                    ..
                })
            ),
            "{span:?}"
        );
    }
}
