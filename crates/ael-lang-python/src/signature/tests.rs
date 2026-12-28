use super::*;
use ael_ast::{RegistryBuilder, SymbolIndex};
use ael_testkit::fixture_str;
use rstest::rstest;

impl Param {
    fn new(name: impl Into<String>, kind: ParamKind) -> Self {
        Self {
            name: name.into(),
            kind,
            default: None,
            annotation: None,
        }
    }

    fn with_default(mut self, default: impl Into<String>) -> Self {
        self.default = Some(default.into());
        self
    }

    fn with_annotation(mut self, annotation: impl Into<String>) -> Self {
        self.annotation = Some(annotation.into());
        self
    }
}

fn signature_shape_of(source: &str, symbol: &str) -> Option<SignatureShape> {
    static REGISTRY: std::sync::LazyLock<ael_ast::Registry> = std::sync::LazyLock::new(|| {
        let mut builder = RegistryBuilder::new();
        crate::register(&mut builder);
        builder.build()
    });
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert("pkg/mod.py", source);
    let span = index.resolve(symbol).next().expect("symbol is indexed");
    SignatureShape::parse(span.kind(), span.signature()?)
}

fn param(name: &str, kind: ParamKind) -> Param {
    Param::new(name, kind)
}

fn callable(params: Vec<Param>) -> SignatureShape {
    SignatureShape {
        params,
        ..SignatureShape::default()
    }
}

#[rstest]
#[case::plain_parameters(
    "def f(a, b):
    pass
",
    "f",
    callable(vec![
        param("a", ParamKind::PositionalOrKeyword),
        param("b", ParamKind::PositionalOrKeyword),
    ]),
)]
#[case::annotations_defaults_variadics_and_return(
    "def f(a: int, b: str = 'x', *args: int, c, d: float = 1.5, **kw) -> list[int]:
    pass
",
    "f",
    SignatureShape {
        is_async: false,
        params: vec![
            param("a", ParamKind::PositionalOrKeyword).with_annotation("int"),
            param("b", ParamKind::PositionalOrKeyword)
                .with_annotation("str")
                .with_default("'x'"),
            param("args", ParamKind::VarPositional).with_annotation("int"),
            param("c", ParamKind::KeywordOnly),
            param("d", ParamKind::KeywordOnly)
                .with_annotation("float")
                .with_default("1.5"),
            param("kw", ParamKind::VarKeyword),
        ],
        returns: Some("list[int]".to_owned()),
    },
)]
#[case::positional_only_and_keyword_only_separators(
    "def f(a, /, b, *, c=1):
    pass
",
    "f",
    callable(vec![
        param("a", ParamKind::PositionalOnly),
        param("b", ParamKind::PositionalOrKeyword),
        param("c", ParamKind::KeywordOnly).with_default("1"),
    ]),
)]
#[case::defaults_holding_commas_strings_and_brackets(
    "def f(a={'k': [1, 2]}, b=(1, 2), c='x, y'):
    pass
",
    "f",
    callable(vec![
        param("a", ParamKind::PositionalOrKeyword).with_default("{'k': [1, 2]}"),
        param("b", ParamKind::PositionalOrKeyword).with_default("(1, 2)"),
        param("c", ParamKind::PositionalOrKeyword).with_default("'x, y'"),
    ]),
)]
#[case::async_function(
    "async def f(a):
    pass
",
    "f",
    SignatureShape {
        is_async: true,
        params: vec![param("a", ParamKind::PositionalOrKeyword)],
        returns: None,
    },
)]
#[case::method_receiver_is_not_part_of_the_call(
    fixture_str!("unit_signature/python_signature_shape_reads_the_call_contract/method_receiver_is_not_part_of_the_call/mod.py"),
    "C.m",
    callable(vec![param("x", ParamKind::PositionalOrKeyword)]),
)]
#[case::classmethod_receiver_is_not_part_of_the_call(
    fixture_str!("unit_signature/python_signature_shape_reads_the_call_contract/classmethod_receiver_is_not_part_of_the_call/mod.py"),
    "C.m",
    callable(vec![param("x", ParamKind::PositionalOrKeyword)]),
)]
#[case::receiver_with_no_other_parameter(
    fixture_str!("unit_signature/python_signature_shape_reads_the_call_contract/receiver_with_no_other_parameter/mod.py"),
    "C.m",
    callable(vec![]),
)]
fn python_signature_shape_reads_the_call_contract(
    #[case] source: &str,
    #[case] symbol: &str,
    #[case] expected: SignatureShape,
) {
    assert_eq!(signature_shape_of(source, symbol), Some(expected));
}

#[test]
fn python_class_header_has_no_signature_shape() {
    let source = "class C(Base):
    pass
";

    assert_eq!(signature_shape_of(source, "C"), None);
}

#[rstest]
#[case::swapped("def f(a, *, b)", "def f(b, a)")]
#[case::with_defaults("def f(a=0, *, b=0)", "def f(b=0, a=0)")]
#[case::between("def f(a, /, b, *, c)", "def f(a, c, b)")]
fn a_keyword_only_parameter_moved_ahead_of_a_positional_one_breaks_callers(
    #[case] before: &str,
    #[case] after: &str,
) {
    assert_eq!(
        classify(SymbolKind::Function, before, after).unwrap().class,
        Breaking
    );
}
