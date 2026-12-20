use std::path::Path;

use rstest::rstest;

fn label_hash(file: &str, tag: &str, src: &str) -> String {
    ael_langs::builtins()
        .extract_labels(Path::new(file), src)
        .into_iter()
        .find(|l| l.tag == tag)
        .and_then(|l| l.scope_hash)
        .expect("scoped label hash")
}

#[rstest]
#[case(
    "sample.rs",
    "pub fn outer(flag: bool) {\n    if flag {\n        let f = || {\n            // @ael-label inner\n            work();\n        };\n        f();\n    }\n}\n",
    "pub fn outer(flag: bool) {\n    if !flag {\n        let f = || {\n            // @ael-label inner\n            work();\n        };\n        f();\n    }\n}\n"
)]
#[case(
    "sample.ts",
    "export function outer(flag: boolean) {\n  if (flag) {\n    const f = () => {\n      // @ael-label inner\n      work();\n    };\n    f();\n  }\n}\n",
    "export function outer(flag: boolean) {\n  if (!flag) {\n    const f = () => {\n      // @ael-label inner\n      work();\n    };\n    f();\n  }\n}\n"
)]
#[case(
    "sample.go",
    "package p\nfunc outer(flag bool) {\n\tif flag {\n\t\tf := func() {\n\t\t\t// @ael-label inner\n\t\t\twork()\n\t\t}\n\t\tf()\n\t}\n}\n",
    "package p\nfunc outer(flag bool) {\n\tif !flag {\n\t\tf := func() {\n\t\t\t// @ael-label inner\n\t\t\twork()\n\t\t}\n\t\tf()\n\t}\n}\n"
)]
#[case(
    "sample.luau",
    "local function outer(flag)\n  if flag then\n    local f = function()\n      -- @ael-label inner\n      work()\n    end\n    f()\n  end\nend\n",
    "local function outer(flag)\n  if not flag then\n    local f = function()\n      -- @ael-label inner\n      work()\n    end\n    f()\n  end\nend\n"
)]
#[case(
    "sample.java",
    "class C {\n  void outer(boolean flag) {\n    if (flag) {\n      Runnable r = () -> {\n        // @ael-label inner\n        work();\n      };\n      r.run();\n    }\n  }\n}\n",
    "class C {\n  void outer(boolean flag) {\n    if (!flag) {\n      Runnable r = () -> {\n        // @ael-label inner\n        work();\n      };\n      r.run();\n    }\n  }\n}\n"
)]
#[case(
    "sample.cs",
    "class C {\n  void Outer(bool flag) {\n    if (flag) {\n      Action a = () => {\n        // @ael-label inner\n        Work();\n      };\n      a();\n    }\n  }\n}\n",
    "class C {\n  void Outer(bool flag) {\n    if (!flag) {\n      Action a = () => {\n        // @ael-label inner\n        Work();\n      };\n      a();\n    }\n  }\n}\n"
)]
#[case(
    "sample.gd",
    "func outer(flag):\n\tif flag:\n\t\tvar f = func():\n\t\t\t# @ael-label inner\n\t\t\twork()\n\t\tf.call()\n",
    "func outer(flag):\n\tif not flag:\n\t\tvar f = func():\n\t\t\t# @ael-label inner\n\t\t\twork()\n\t\tf.call()\n"
)]
#[case(
    "sample.ex",
    "defmodule M do\n  def outer(flag) do\n    if flag do\n      f = fn ->\n        # @ael-label inner\n        work()\n      end\n      f.()\n    end\n  end\nend\n",
    "defmodule M do\n  def outer(flag) do\n    if not flag do\n      f = fn ->\n        # @ael-label inner\n        work()\n      end\n      f.()\n    end\n  end\nend\n"
)]
fn nested_anonymous_callable_label_prefers_enclosing_named_scope(
    #[case] file: &str,
    #[case] before: &str,
    #[case] after: &str,
) {
    assert_ne!(
        label_hash(file, "inner", before),
        label_hash(file, "inner", after)
    );
}

#[rstest]
#[case(
    "sample.rs",
    "const OTHER: i32 = 1;\nstatic F: fn() = || {\n    // @ael-label anon\n    work();\n};\n",
    "const OTHER: i32 = 2;\nstatic F: fn() = || {\n    // @ael-label anon\n    work();\n};\n",
    "const OTHER: i32 = 1;\nstatic F: fn() = || {\n    // @ael-label anon\n    other();\n};\n"
)]
#[case(
    "sample.ts",
    "const other = 1;\nconst f = () => {\n  // @ael-label anon\n  work();\n};\n",
    "const other = 2;\nconst f = () => {\n  // @ael-label anon\n  work();\n};\n",
    "const other = 1;\nconst f = () => {\n  // @ael-label anon\n  other();\n};\n"
)]
#[case(
    "sample.go",
    "package p\nvar other = 1\nvar f = func() {\n\t// @ael-label anon\n\twork()\n}\n",
    "package p\nvar other = 2\nvar f = func() {\n\t// @ael-label anon\n\twork()\n}\n",
    "package p\nvar other = 1\nvar f = func() {\n\t// @ael-label anon\n\tother()\n}\n"
)]
#[case(
    "sample.luau",
    "local other = 1\nlocal f = function()\n  -- @ael-label anon\n  work()\nend\n",
    "local other = 2\nlocal f = function()\n  -- @ael-label anon\n  work()\nend\n",
    "local other = 1\nlocal f = function()\n  -- @ael-label anon\n  other()\nend\n"
)]
#[case(
    "sample.ex",
    "other = 1\nf = fn ->\n  # @ael-label anon\n  work()\nend\n",
    "other = 2\nf = fn ->\n  # @ael-label anon\n  work()\nend\n",
    "other = 1\nf = fn ->\n  # @ael-label anon\n  other()\nend\n"
)]
fn standalone_anonymous_callable_label_scopes_to_itself(
    #[case] file: &str,
    #[case] base: &str,
    #[case] sibling_changed: &str,
    #[case] body_changed: &str,
) {
    let base_hash = label_hash(file, "anon", base);
    assert_eq!(base_hash, label_hash(file, "anon", sibling_changed));
    assert_ne!(base_hash, label_hash(file, "anon", body_changed));
}
