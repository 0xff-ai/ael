use rstest::rstest;

use super::*;

fn positional(name: &str) -> Param {
    Param::new(name, ParamKind::PositionalOrKeyword)
}

fn positional_only(name: &str) -> Param {
    Param::new(name, ParamKind::PositionalOnly)
}

fn keyword_only(name: &str) -> Param {
    Param::new(name, ParamKind::KeywordOnly)
}

fn var_positional() -> Param {
    Param::new("args", ParamKind::VarPositional)
}

fn var_keyword() -> Param {
    Param::new("kwargs", ParamKind::VarKeyword)
}

fn shape(params: Vec<Param>) -> SignatureShape {
    SignatureShape {
        params,
        ..SignatureShape::default()
    }
}

fn name(value: &str) -> String {
    value.to_owned()
}

#[rstest]
#[case::optional_keyword_only_added(
    vec![positional("a")],
    vec![positional("a"), keyword_only("b").with_default("1")],
    Compatibility::Compatible,
    ReasonKind::OptionalParameterAdded { name: name("b") },
)]
#[case::optional_positional_appended(
    vec![positional("a")],
    vec![positional("a"), positional("b").with_default("1")],
    Compatibility::Compatible,
    ReasonKind::OptionalParameterAdded { name: name("b") },
)]
#[case::optional_positional_added_where_args_collects(
    vec![positional("a"), var_positional()],
    vec![positional("a"), positional("b").with_default("1"), var_positional()],
    Compatibility::Breaking,
    ReasonKind::OptionalPositionalShiftsVarArgs { name: name("b") },
)]
#[case::optional_positional_inserted_before_existing(
    vec![positional("a"), positional("b")],
    vec![positional("a"), positional("c").with_default("1"), positional("b")],
    Compatibility::Breaking,
    ReasonKind::OptionalPositionalInserted { name: name("c") },
)]
#[case::required_parameter_added(
    vec![positional("a")],
    vec![positional("a"), positional("b")],
    Compatibility::Breaking,
    ReasonKind::RequiredParameterAdded { name: name("b") },
)]
#[case::var_positional_added(
    vec![positional("a")],
    vec![positional("a"), var_positional()],
    Compatibility::Compatible,
    ReasonKind::VarPositionalAdded,
)]
#[case::var_keyword_added(
    vec![positional("a")],
    vec![positional("a"), var_keyword()],
    Compatibility::Compatible,
    ReasonKind::VarKeywordAdded,
)]
#[case::var_positional_removed(
    vec![positional("a"), var_positional()],
    vec![positional("a")],
    Compatibility::Breaking,
    ReasonKind::VarPositionalRemoved,
)]
#[case::var_keyword_removed(
    vec![positional("a"), var_keyword()],
    vec![positional("a")],
    Compatibility::Breaking,
    ReasonKind::VarKeywordRemoved,
)]
#[case::positional_only_renamed(
    vec![positional_only("a")],
    vec![positional_only("b")],
    Compatibility::Compatible,
    ReasonKind::PositionalOnlyRenamed { from: name("a"), to: name("b") },
)]
#[case::positional_or_keyword_renamed(
    vec![positional("a"), positional("lock")],
    vec![positional("a"), positional("snapshot")],
    Compatibility::Breaking,
    ReasonKind::ParameterRenamed { from: name("lock"), to: name("snapshot") },
)]
#[case::keyword_only_renamed(
    vec![positional("a"), keyword_only("lock")],
    vec![positional("a"), keyword_only("snapshot")],
    Compatibility::Breaking,
    ReasonKind::ParameterRenamed { from: name("lock"), to: name("snapshot") },
)]
#[case::renamed_where_var_keyword_now_collects_the_old_name(
    vec![positional("a"), positional("lock")],
    vec![positional("a"), positional("snapshot"), var_keyword()],
    Compatibility::Review,
    ReasonKind::ParameterRenamedIntoVarKeyword { from: name("lock"), to: name("snapshot") },
)]
#[case::parameter_removed(
    vec![positional("a"), positional("b")],
    vec![positional("a")],
    Compatibility::Breaking,
    ReasonKind::ParameterRemoved { name: name("b") },
)]
#[case::default_removed(
    vec![positional("a").with_default("1")],
    vec![positional("a")],
    Compatibility::Breaking,
    ReasonKind::DefaultRemoved { name: name("a") },
)]
#[case::default_added(
    vec![positional("a")],
    vec![positional("a").with_default("1")],
    Compatibility::Compatible,
    ReasonKind::DefaultAdded { name: name("a") },
)]
#[case::default_changed(
    vec![positional("a").with_default("1")],
    vec![positional("a").with_default("2")],
    Compatibility::Compatible,
    ReasonKind::DefaultChanged { name: name("a") },
)]
#[case::positional_or_keyword_made_keyword_only(
    vec![positional("a")],
    vec![keyword_only("a")],
    Compatibility::Breaking,
    ReasonKind::KindNarrowed { name: name("a"), to: ParamKind::KeywordOnly },
)]
#[case::positional_or_keyword_made_positional_only(
    vec![positional("a")],
    vec![positional_only("a")],
    Compatibility::Breaking,
    ReasonKind::KindNarrowed { name: name("a"), to: ParamKind::PositionalOnly },
)]
#[case::keyword_only_made_positional_or_keyword(
    vec![positional("a"), keyword_only("b")],
    vec![positional("a"), positional("b")],
    Compatibility::Compatible,
    ReasonKind::KindWidened { name: name("b") },
)]
#[case::positional_only_made_positional_or_keyword(
    vec![positional_only("a")],
    vec![positional("a")],
    Compatibility::Compatible,
    ReasonKind::KindWidened { name: name("a") },
)]
#[case::positional_parameters_reordered(
    vec![positional("a"), positional("b")],
    vec![positional("b"), positional("a")],
    Compatibility::Breaking,
    ReasonKind::PositionalOrderChanged,
)]
#[case::parameter_annotation_changed(
    vec![positional("a").with_annotation("int")],
    vec![positional("a").with_annotation("str")],
    Compatibility::Review,
    ReasonKind::AnnotationChanged { name: name("a") },
)]
#[case::parameter_annotation_added(
    vec![positional("a")],
    vec![positional("a").with_annotation("int")],
    Compatibility::Review,
    ReasonKind::AnnotationChanged { name: name("a") },
)]
fn classifies_a_parameter_change(
    #[case] before: Vec<Param>,
    #[case] after: Vec<Param>,
    #[case] class: Compatibility,
    #[case] reason: ReasonKind,
) {
    let compat = classify(&shape(before), &shape(after));

    assert_eq!(compat.class, class);
    assert!(
        compat.reasons.contains(&Reason {
            class,
            kind: reason
        }),
        "missing reason in {:?}",
        compat.reasons
    );
}

#[test]
fn return_annotation_change_needs_review() {
    let before = SignatureShape {
        returns: Some(name("int")),
        ..SignatureShape::default()
    };
    let after = SignatureShape {
        returns: Some(name("str")),
        ..SignatureShape::default()
    };

    let compat = classify(&before, &after);

    assert_eq!(compat.class, Compatibility::Review);
    assert_eq!(
        compat.reasons,
        [Reason {
            class: Compatibility::Review,
            kind: ReasonKind::ReturnAnnotationChanged,
        }]
    );
}

#[rstest]
#[case::became_async(false, true)]
#[case::stopped_being_async(true, false)]
fn changing_async_is_breaking(#[case] was_async: bool, #[case] now_async: bool) {
    let before = SignatureShape {
        is_async: was_async,
        ..SignatureShape::default()
    };
    let after = SignatureShape {
        is_async: now_async,
        ..SignatureShape::default()
    };

    let compat = classify(&before, &after);

    assert_eq!(compat.class, Compatibility::Breaking);
    assert_eq!(
        compat.reasons,
        [Reason {
            class: Compatibility::Breaking,
            kind: ReasonKind::AsyncChanged { now_async },
        }]
    );
}

#[test]
fn identical_shapes_are_compatible_with_no_reasons() {
    let signature = shape(vec![
        positional("a").with_default("1"),
        keyword_only("b"),
        var_keyword(),
    ]);

    let compat = classify(&signature, &signature.clone());

    assert_eq!(compat.class, Compatibility::Compatible);
    assert!(compat.reasons.is_empty());
}

#[test]
fn most_severe_reason_sets_the_class_and_every_reason_is_kept() {
    let before = shape(vec![
        positional("a").with_annotation("int"),
        positional("b"),
    ]);
    let after = shape(vec![
        positional("a").with_annotation("str"),
        positional("b"),
        keyword_only("c").with_default("1"),
        positional("d"),
    ]);

    let compat = classify(&before, &after);

    let classes: Vec<_> = compat.reasons.iter().map(|reason| reason.class).collect();
    assert_eq!(compat.class, Compatibility::Breaking);
    assert!(classes.contains(&Compatibility::Review));
    assert!(classes.contains(&Compatibility::Compatible));
    assert!(classes.contains(&Compatibility::Breaking));
}

#[test]
fn compatibility_orders_from_compatible_to_breaking() {
    assert!(Compatibility::Compatible < Compatibility::Review);
    assert!(Compatibility::Review < Compatibility::Breaking);
}

#[test]
fn kind_narrowed_message_names_the_broken_call_form() {
    let to_kw = ReasonKind::KindNarrowed {
        name: name("a"),
        to: ParamKind::KeywordOnly,
    }
    .to_string();
    let to_pos = ReasonKind::KindNarrowed {
        name: name("a"),
        to: ParamKind::PositionalOnly,
    }
    .to_string();

    assert!(to_kw.contains("positional callers fail"), "{to_kw}");
    assert!(
        to_pos.contains("keyword callers using `a=` fail"),
        "{to_pos}"
    );
}
