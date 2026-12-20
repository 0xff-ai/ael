//! Dynamic invariants verified against every language pack registered in `ael_langs::builtins()`.

use std::path::Path;

use libtest_mimic::{Arguments, Failed, Trial};

fn probe_path(meta: &ael_ast::LanguageMeta) -> String {
    if let Some(ext) = meta.extensions.first() {
        format!("probe.{ext}")
    } else if let Some(name) = meta.exact_filenames.first() {
        (*name).to_owned()
    } else {
        panic!(
            "language `{}` has no extensions or exact_filenames",
            meta.id
        );
    }
}

fn main() {
    let args = Arguments::from_args();
    let registry = ael_langs::builtins();
    let mut trials = Vec::new();

    for meta in registry.languages() {
        let id = meta.id;
        let path = probe_path(meta);

        trials.push(Trial::test(format!("syntax_rules::{id}"), move || {
            registry.assert_valid_syntax_rules_for(id);
            Ok(())
        }));

        trials.push(Trial::test(
            format!("label_comment_forms::{id}"),
            move || {
                for form in meta.label_comment_forms {
                    let source = format!("{}\n", form.replace("<tag>", "probe_tag"));
                    let labels = registry.extract_labels(Path::new(&path), &source);
                    let tags: Vec<_> = labels.into_iter().map(|label| label.tag).collect();
                    if tags != vec!["probe_tag".to_owned()] {
                        return Err(Failed::from(format!(
                            "{id}: `{form}` extracted tags {tags:?}"
                        )));
                    }
                }
                Ok(())
            },
        ));

        let deep_path = probe_path(meta);
        trials.push(Trial::test(format!("deep_ast::{id}"), move || {
            let deep = format!("{}1{}", "(".repeat(25_000), ")".repeat(25_000));
            let result = std::thread::Builder::new()
                .name(format!("ael-deep-{id}"))
                .stack_size(512 * 1024)
                .spawn(move || {
                    let _ = registry.extract_symbols(Path::new(&deep_path), &deep);
                    let _ = registry.extract_labels(Path::new(&deep_path), &deep);
                })
                .map_err(|err| Failed::from(format!("spawn worker thread for {id}: {err}")))?
                .join();
            if result.is_err() {
                return Err(Failed::from(format!(
                    "{id}: panicked or overflowed stack on deeply nested input"
                )));
            }
            Ok(())
        }));
    }

    libtest_mimic::run(&args, trials).exit();
}
