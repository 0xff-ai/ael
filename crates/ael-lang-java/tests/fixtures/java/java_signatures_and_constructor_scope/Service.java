public class Service {
 Service() { init(); // @ael-label setup
 finish(); }
 /** @ael-label route */
 @GetMapping("/items")
 public static <T> T get(T key) throws Failure {return key;}
 String s="""
 // @ael-label fake
 """;
}