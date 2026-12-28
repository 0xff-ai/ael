//! Repositories written as one inline string.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{KCL_CHANGE_IMPORTS, KCL_IMPORTS, TestRepo};

/// Title and statement for entities whose text does not matter: `ael.Component("a") {**_doc}`.
const DOC: &str = r#"_doc = {title = "Fixture", statement = "Fixture."}"#;

const FILE_MARKER: &str = "//- ";
const ERROR_MARKER: &str = "# error: ";

/// An error at a line of a fixture file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FixtureError {
    /// Path relative to the repository root. [`TestRepo::assert_errors`] also accepts it below the root.
    pub file: PathBuf,
    /// One-based line.
    pub line: u64,
    pub rule: String,
    pub message: String,
}

impl TestRepo {
    /// Write the files of `fixture` into a new directory without Git. See [`Self::write_fixture`].
    ///
    /// # Panics
    /// Panics if `fixture` is malformed, or on filesystem errors.
    #[must_use]
    pub fn from_fixture(fixture: &str) -> Self {
        let repo = Self::non_git();
        repo.write_fixture(fixture);
        repo
    }

    /// Write several files from one string, replacing files that exist.
    ///
    /// A line `//- <path>` starts each file. The indentation shared by all lines is removed, so the
    /// fixture can be indented with the test:
    ///
    /// ```
    /// # use ael_testkit::TestRepo;
    /// let repo = TestRepo::from_fixture(r#"
    ///     //- src/lib.rs
    ///     pub fn run() {}
    ///
    ///     //- .ael/system.k
    ///     ael.Component("app") {**_doc}
    /// "#);
    /// ```
    ///
    /// A `.k` file below `.ael/` that has no `import` line gets the usual imports and `_doc`, a
    /// placeholder title and statement. `.ael/kcl.mod` is written unless it exists.
    ///
    /// # Panics
    /// Panics if the first line is not a `//- <path>` line, if another line is indented less than
    /// it, or on filesystem errors.
    pub fn write_fixture(&self, fixture: &str) -> &Self {
        let text = unindent::unindent(fixture);
        let files = text.strip_prefix(FILE_MARKER).unwrap_or_else(|| {
            panic!(
                "a fixture starts with `//- <path>`, and no line is indented less than it:\n{text}"
            )
        });
        for file in files.split(&format!("\n{FILE_MARKER}")) {
            let (path, body) = file.split_once('\n').unwrap_or((file, ""));
            let path = path.trim();
            self.write(
                path,
                &format!("{}{}\n", prelude(path, body), body.trim_end()),
            );
        }
        if !self.path(".ael/kcl.mod").exists() {
            self.with_kcl_mod("fixture", &[]);
        }
        self
    }

    /// Assert that `actual` are exactly the errors announced by comments in the spec files.
    ///
    /// The comment `# error: <rule> <text>` expects one error of `rule` at its line, with a message
    /// that contains `<text>`. The text is optional.
    ///
    /// # Panics
    /// Panics if an error is missing or was not announced, or on filesystem errors.
    #[track_caller]
    pub fn assert_errors(&self, actual: impl IntoIterator<Item = FixtureError>) {
        let mut expected = Vec::new();
        self.collect_expected_errors(&self.path(".ael"), &mut expected);
        expected.sort();

        let mut unmatched = expected.clone();
        let mut actual: Vec<_> = actual
            .into_iter()
            .map(|mut error| {
                if let Ok(relative) = error.file.strip_prefix(self.root()) {
                    error.file = relative.to_owned();
                }
                let announced = unmatched.iter().position(|e| {
                    (&e.file, e.line, &e.rule) == (&error.file, error.line, &error.rule)
                        && error.message.contains(&e.message)
                });
                announced.map_or(error, |index| unmatched.remove(index))
            })
            .collect();
        actual.sort();
        assert_eq!(
            actual, expected,
            "actual errors (left) differ from the comments (right)"
        );
    }

    fn collect_expected_errors(&self, dir: &Path, errors: &mut Vec<FixtureError>) {
        for entry in fs::read_dir(dir).expect("read spec dir") {
            let path = entry.expect("read spec dir entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != ".gen") {
                    self.collect_expected_errors(&path, errors);
                }
            } else if path.extension().is_some_and(|extension| extension == "k") {
                let text = fs::read_to_string(&path).expect("read spec file");
                for (line, content) in (1..).zip(text.lines()) {
                    let Some((_, comment)) = content.split_once(ERROR_MARKER) else {
                        continue;
                    };
                    let (rule, message) = comment.split_once(' ').unwrap_or((comment, ""));
                    errors.push(FixtureError {
                        file: path
                            .strip_prefix(self.root())
                            .expect("below root")
                            .to_owned(),
                        line,
                        rule: rule.to_owned(),
                        message: message.trim().to_owned(),
                    });
                }
            }
        }
    }
}

/// Text to put before `body`: imports and `_doc` for a spec file that has no imports.
fn prelude(path: &str, body: &str) -> String {
    let is_spec =
        path.starts_with(".ael/") && Path::new(path).extension().is_some_and(|e| e == "k");
    if !is_spec || body.lines().any(|line| line.starts_with("import ")) {
        return String::new();
    }
    let imports = if path.starts_with(".ael/changes/") {
        KCL_CHANGE_IMPORTS
    } else {
        KCL_IMPORTS
    };
    format!("{imports}\n{DOC}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
        //- main.go
        func main() {
        	run()
        }

        //- .ael/system.k
        ael.Component("a") {
            **_doc
        }

        //- .ael/own.k
        import ael
        _bad = 1 # error: spec/schema wrong type
    "#;

    fn error(message: &str) -> FixtureError {
        FixtureError {
            file: ".ael/own.k".into(),
            line: 2,
            rule: "spec/schema".to_owned(),
            message: message.to_owned(),
        }
    }

    #[test]
    fn writes_each_file_without_the_shared_indentation() {
        let repo = TestRepo::from_fixture(FIXTURE);
        let read = |path| fs::read_to_string(repo.path(path)).unwrap();
        assert_eq!(read("main.go"), "func main() {\n\trun()\n}\n");
        assert_eq!(
            read(".ael/system.k"),
            format!("{KCL_IMPORTS}\n{DOC}\nael.Component(\"a\") {{\n    **_doc\n}}\n")
        );
        assert!(read(".ael/own.k").starts_with("import ael\n_bad"));
        assert!(repo.path(".ael/kcl.mod").exists());
    }

    #[test]
    fn keeps_an_existing_manifest() {
        let repo = TestRepo::from_fixture("//- .ael/kcl.mod\n[package]\n");
        repo.write_fixture("//- src/lib.rs");
        let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
        assert_eq!(manifest, "[package]\n");
    }

    #[test]
    #[should_panic(expected = "no line is indented less than it")]
    fn rejects_a_line_indented_less_than_the_first() {
        let _ = TestRepo::from_fixture("\n    //- src/lib.rs\nfn a() {}\n");
    }

    #[test]
    fn accepts_the_announced_errors() {
        let repo = TestRepo::from_fixture(FIXTURE);
        repo.assert_errors([error("a wrong type here")]);
        let absolute = FixtureError {
            file: repo.path(".ael/own.k"),
            ..error("wrong type")
        };
        repo.assert_errors([absolute]);
    }

    #[test]
    #[should_panic(expected = "differ from the comments")]
    fn rejects_a_missing_error() {
        TestRepo::from_fixture(FIXTURE).assert_errors([]);
    }

    #[test]
    #[should_panic(expected = "differ from the comments")]
    fn rejects_an_error_with_another_message() {
        TestRepo::from_fixture(FIXTURE).assert_errors([error("something else")]);
    }

    #[test]
    #[should_panic(expected = "differ from the comments")]
    fn rejects_a_repeated_error() {
        TestRepo::from_fixture(FIXTURE).assert_errors([error("wrong type"), error("wrong type")]);
    }
}
