pub fn compute() -> i32 { 42 }
#[cfg(test)]
mod tests {
    #[test]
    fn inline_test() { assert_eq!(super::compute(), 42); }
}
