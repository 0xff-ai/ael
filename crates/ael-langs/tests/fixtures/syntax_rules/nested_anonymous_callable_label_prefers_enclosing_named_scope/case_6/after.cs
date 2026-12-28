class C {
  void Outer(bool flag) {
    if (!flag) {
      Action a = () => {
        // @ael-label inner
        Work();
      };
      a();
    }
  }
}
