export function outer(flag: boolean) {
  if (!flag) {
    const f = () => {
      // @ael-label inner
      work();
    };
    f();
  }
}
