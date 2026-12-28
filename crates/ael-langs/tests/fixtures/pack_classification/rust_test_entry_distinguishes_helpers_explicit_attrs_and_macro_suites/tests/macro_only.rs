
macro_rules! rgtest {
    ($name:ident, $body:block) => { #[test] fn $name() $body };
}
rgtest!(generated_case, { assert_eq!(1, 1); });
