class C {
  void outer(boolean flag) {
    if (!flag) {
      Runnable r = () -> {
        // @ael-label inner
        work();
      };
      r.run();
    }
  }
}
