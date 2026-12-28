
#[contest]
pub fn not_a_test() {}

#[cfg(test)]
mod tests {
    fn helper_setup() {}
    #[test] fn unit_ok() { helper_setup(); }
    #[bench] fn bench_ok() {}
    #[test_case(1)] fn case_ok() {}
    #[rstest] fn rstest_ok() {}
}
