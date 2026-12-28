
// @ael-label top.rust:1
pub fn demo() {
 let s = "// @ael-label not-a-comment";
 /* multi-line
 * @ael-label inner_rust-label
 */
 let _ = s;
}