
// @ael-label c.top
int f(void) {
 const char *s = "/* @ael-label fake */";
 /* @ael-label c.inner:2 */
 return s != 0;
}