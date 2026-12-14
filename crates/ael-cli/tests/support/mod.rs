pub fn assert_human_review(text: &str) {
    assert!(text.contains("spec/readonly"), "{text}");
    assert!(text.contains("Ask the user to review"), "{text}");
    assert_no_acceptance_hints(text);
}

pub fn assert_no_acceptance_hints(text: &str) {
    for hint in [
        "--allow-spec-edit",
        "ael.allowSpecEdit",
        "AEL_ALLOW_SPEC_EDIT",
        "ael doc overview",
    ] {
        assert!(!text.contains(hint), "{text}");
    }
}
