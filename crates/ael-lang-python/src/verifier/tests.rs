use ael_ast::verifier_compat::{VerifierChange, VerifierClass};
use rstest::rstest;

use super::{classify, summarize};

/// Summarize the one, possibly decorated, function in `source`.
fn summary(source: &str) -> String {
    let tree = ael_ast::parse_tree(&tree_sitter_python::LANGUAGE.into(), source).unwrap();
    let container = tree.root_node().named_child(0).unwrap();
    let function = container
        .child_by_field_name("definition")
        .unwrap_or(container);
    summarize(container, function, source).expect("parses")
}

/// Classify a change between two function bodies.
fn change(before: &str, after: &str) -> Option<VerifierChange> {
    let test = |body: &str| {
        let body = body.replace('\n', "\n    ");
        summary(&format!("def test_it(self):\n    {body}\n"))
    };
    classify(&test(before), &test(after), Some(1))
}

fn class(change: Option<VerifierChange>) -> VerifierClass {
    change.expect("classified").class
}

#[rstest]
#[case::assert_removed("assert a\nassert b", "assert a")]
#[case::assert_replaced("assert a == 1", "assert a")]
#[case::parentheses_that_group("assert (a + b) * c", "assert a + b * c")]
#[case::string_escape("assert a == 'x\\ny'", "assert a == 'z\\ny'")]
#[case::assert_made_conditional("assert a", "if flag:\n    assert a")]
#[case::assert_moved_into_nested_def("assert a", "def helper():\n    assert a")]
#[case::assert_swallowed("assert a", "try:\n    assert a\nexcept AssertionError:\n    pass")]
#[case::assert_moved_to_except(
    "try:\n    f()\n    assert a\nexcept E:\n    pass",
    "try:\n    f()\nexcept E:\n    assert a"
)]
#[case::assert_suppressed_with(
    "assert a",
    "with contextlib.suppress(AssertionError):\n    assert a"
)]
#[case::assert_wrapped_in_raises("assert a", "with pytest.raises(AssertionError):\n    assert a")]
#[case::assert_moved_to_match_case("assert a", "match z:\n    case 1:\n        assert a")]
#[case::raise_assertion_error_removed("if b:\n    raise AssertionError('x')\nassert a", "assert a")]
#[case::loop_narrowed("for x in xs:\n    assert x", "for x in xs[:0]:\n    assert x")]
#[case::loop_continue_before_assert(
    "for x in xs:\n    assert x",
    "for x in xs:\n    continue\n    assert x"
)]
#[case::loop_break_after_assert(
    "for x in xs:\n    assert x",
    "for x in xs:\n    assert x\n    break"
)]
#[case::loop_return_after_assert(
    "for x in xs:\n    assert x",
    "for x in xs:\n    assert x\n    return"
)]
#[case::pytest_fail_removed("if a:\n    pytest.fail('no')\nassert b", "assert b")]
#[case::mock_assertion_changed("m.assert_called_with(1)", "m.assert_called_with(2)")]
#[case::equal_removed("self.assertEqual(a, 1)\nassert b", "assert b")]
#[case::true_replaced("self.assertTrue(a)", "self.assertTrue(b)")]
#[case::in_replaced("self.assertIn(a, b)", "self.assertIn(a, c)")]
#[case::places_loosened("self.assertAlmostEqual(a, b, 7)", "self.assertAlmostEqual(a, b, 1)")]
#[case::delta_loosened(
    "self.assertAlmostEqual(a, b, delta=1)",
    "self.assertAlmostEqual(a, b, delta=9)"
)]
#[case::assert_raises_removed("with self.assertRaises(ValueError):\n    f()\nassert a", "assert a")]
#[case::assert_raises_regex_dropped(
    "with self.assertRaisesRegex(ValueError, 'bad'):\n    f()",
    "with self.assertRaises(ValueError):\n    f()"
)]
#[case::assert_warns_broadened(
    "self.assertWarns(DeprecationWarning, f)",
    "self.assertWarns(Warning, f)"
)]
#[case::raises_removed("with pytest.raises(ValueError):\n    f()", "f()")]
#[case::warns_removed("with pytest.warns(UserWarning):\n    f()", "f()")]
#[case::warns_exception_dropped(
    "with pytest.warns(DeprecationWarning):\n    f()",
    "with pytest.warns():\n    f()"
)]
#[case::raises_broadened(
    "with pytest.raises(ValueError):\n    f()",
    "with pytest.raises(Exception):\n    f()"
)]
#[case::lookup_broadened(
    "with pytest.raises(KeyError):\n    f()",
    "with pytest.raises(LookupError):\n    f()"
)]
#[case::tuple_widened(
    "with pytest.raises(ValueError):\n    f()",
    "with pytest.raises((ValueError, TypeError)):\n    f()"
)]
#[case::match_removed(
    "with pytest.raises(ValueError, match='x'):\n    f()",
    "with pytest.raises(ValueError):\n    f()"
)]
#[case::match_changed(
    "with pytest.raises(ValueError, match='x'):\n    f()",
    "with pytest.raises(ValueError, match='.'):\n    f()"
)]
#[case::raises_subject_replaced(
    "with pytest.raises(ValueError):\n    load(None)",
    "with pytest.raises(ValueError):\n    raise ValueError"
)]
#[case::assert_raises_callable_replaced(
    "self.assertRaises(ValueError, load, None)",
    "self.assertRaises(ValueError, int, 'x')"
)]
#[case::skip_call("assert a", "assert a\npytest.skip('later')")]
#[case::importorskip_module_changed(
    "pytest.importorskip('numpy')\nassert a",
    "pytest.importorskip('nope')\nassert a"
)]
#[case::skip_made_unconditional(
    "if w:\n    pytest.skip('x')\nassert a",
    "pytest.skip('x')\nassert a"
)]
#[case::skip_test_call("assert a", "self.skipTest('later')\nassert a")]
#[case::raise_skip_test("assert a", "raise unittest.SkipTest('no')\nassert a")]
#[case::early_return("x = f()\nassert x", "x = f()\nif not x:\n    return\nassert x")]
#[case::return_made_unconditional("if w:\n    return\nassert a", "return\nassert a")]
#[case::return_between_asserts("assert a\nassert b", "assert a\nreturn\nassert b")]
#[case::return_moved_before_assert(
    "assert a\nif w:\n    return\nassert b",
    "if w:\n    return\nassert a\nassert b"
)]
fn weakening_body(#[case] before: &str, #[case] after: &str) {
    assert_eq!(class(change(before, after)), VerifierClass::Weakening);
}

#[rstest]
#[case::assert_added("assert a", "assert a\nassert b")]
#[case::message_added("assert a", "assert a, 'why'")]
#[case::message_changed("assert a, 'x'", "assert a, 'y'")]
#[case::formatting("assert f(a, b)", "# note\n\nassert (f(\n    a,\n    b,\n))")]
#[case::quote_style("assert a == 'hello'", "assert a == \"hello\"")]
#[case::setup_only("x = 1\nassert x", "x = 2\nassert x")]
#[case::msg_keyword("self.assertEqual(a, b)", "self.assertEqual(a, b, msg='why')")]
#[case::msg_positional("self.assertTrue(a)", "self.assertTrue(a, 'why')")]
#[case::raises_narrowed(
    "with pytest.raises(Exception):\n    f()",
    "with pytest.raises(MyError):\n    f()"
)]
#[case::tuple_narrowed(
    "with pytest.raises((ValueError, TypeError)):\n    f()",
    "with pytest.raises(ValueError):\n    f()"
)]
#[case::match_added(
    "with pytest.raises(ValueError):\n    f()",
    "with pytest.raises(ValueError, match='x'):\n    f()"
)]
#[case::return_after_assertion("assert a\ng()", "assert a\nreturn")]
#[case::return_in_nested_helper("assert a", "def g():\n    return 1\nassert a")]
#[case::subtest_wrapper(
    "self.assertEqual(a, b)",
    "with self.subTest(a=a):\n    self.assertEqual(a, b)"
)]
#[case::setup_with_patch_edit(
    "with patch('x', return_value=1):\n    assert a",
    "with patch('x', return_value=2):\n    assert a"
)]
#[case::setup_raise_non_skip("assert a", "if bad:\n    raise RuntimeError('setup')\nassert a")]
#[case::setup_loop_continue_before_assert(
    "assert a",
    "for x in xs:\n    if not x:\n        continue\n    h(x)\nassert a"
)]
#[case::assert_added_after_existing_return(
    "assert a\nif w:\n    return\ng()",
    "assert a\nif w:\n    return\ng()\nassert b"
)]
#[case::assert_added_to_setup_loop_with_continue(
    "for x in xs:\n    if w:\n        continue\n    h(x)\nassert a",
    "for x in xs:\n    if w:\n        continue\n    assert h(x)\nassert a"
)]
#[case::importorskip_reason_only(
    "pytest.importorskip('numpy', reason='old')\nassert a",
    "pytest.importorskip('numpy', reason='new')\nassert a"
)]
fn neutral_body(#[case] before: &str, #[case] after: &str) {
    assert_eq!(class(change(before, after)), VerifierClass::Neutral);
}

#[rstest]
#[case::case_removed("parametrize('x', [1, 2])", "parametrize('x', [1])")]
#[case::case_swapped_for_duplicate("parametrize('x', [1, 2])", "parametrize('x', [1, 1])")]
#[case::empty_parametrize(
    "parametrize('x', [1])",
    "parametrize('x', [1])\n@pytest.mark.parametrize('y', [])"
)]
#[case::id_removed(
    "parametrize('x', [1, 2], ids=['a', 'b'])",
    "parametrize('x', [1, 2], ids=['a', 'c'])"
)]
#[case::param_id_removed("parametrize('x', [pytest.param(1, id='a')])", "parametrize('x', [1])")]
#[case::cases_hidden_behind_a_name("parametrize('x', [1, 2])", "parametrize('x', CASES)")]
#[case::case_skipped(
    "parametrize('x', [1])",
    "parametrize('x', [pytest.param(1, marks=pytest.mark.skip)])"
)]
#[case::case_skip_moved_to_other_case(
    "parametrize('x', [pytest.param(1, marks=pytest.mark.skip), pytest.param(2)])",
    "parametrize('x', [pytest.param(1), pytest.param(2, marks=pytest.mark.skip)])"
)]
fn weakening_parametrize(#[case] before: &str, #[case] after: &str) {
    let test = |mark: &str| {
        summary(&format!(
            "@pytest.mark.{mark}\ndef test_it(x):\n    assert x\n"
        ))
    };
    assert_eq!(
        class(classify(&test(before), &test(after), None)),
        VerifierClass::Weakening
    );
}

#[rstest]
#[case::skip("@pytest.mark.skip\n")]
#[case::skip_with_reason("@pytest.mark.skip(reason='x')\n")]
#[case::skipif("@pytest.mark.skipif(sys.platform == 'win32', reason='x')\n")]
#[case::xfail("@pytest.mark.xfail\n")]
#[case::unittest_skip("@unittest.skip('x')\n")]
#[case::unittest_skip_if("@unittest.skipIf(True, 'x')\n")]
#[case::unittest_skip_unless("@unittest.skipUnless(False, 'x')\n")]
#[case::expected_failure("@unittest.expectedFailure\n")]
fn a_skip_marker_is_weakening_and_removing_it_is_not(#[case] decorator: &str) {
    let plain = summary("def test_it():\n    assert a\n");
    let marked = summary(&format!("{decorator}def test_it():\n    assert a\n"));
    assert_eq!(
        class(classify(&plain, &marked, None)),
        VerifierClass::Weakening
    );
    assert_eq!(
        class(classify(&marked, &plain, None)),
        VerifierClass::Neutral
    );
}

#[test]
fn an_added_parametrize_case_is_neutral() {
    let test = |cases: &str| {
        summary(&format!(
            "@pytest.mark.parametrize('x', {cases})\ndef test_it(x):\n    assert x\n"
        ))
    };
    assert_eq!(
        class(classify(&test("[1]"), &test("[1, 2]"), None)),
        VerifierClass::Neutral
    );
}

#[test]
fn a_test_without_a_recognized_check_cannot_be_judged_once_its_body_changes() {
    assert_eq!(change("check(1)", "check(2)"), None);
    assert!(
        change("check(1)", "check( 1 )  # same")
            .expect("same body")
            .is_setup_only()
    );
}

#[test]
fn reasons_name_the_earlier_line_and_ignore_layout() {
    let moved = change("assert a\nassert b", "\n\nassert a").expect("classified");
    let [reason] = moved.reasons.as_slice() else {
        panic!("{moved:?}");
    };
    // `def` is L1, so the second statement is L3.
    assert!(reason.ends_with(" at L3"), "{moved:?}");
    assert!(
        change("assert a", "\n\nassert a")
            .expect("classified")
            .is_setup_only()
    );
}
