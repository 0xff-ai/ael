pub fn alpha() -> i32 { 2 }
pub fn beta() -> i32 { 2 }

#[cfg(test)]
mod tests {
    #[test]
    fn test_alpha() { assert_eq!(super::alpha(), 1); }
}
