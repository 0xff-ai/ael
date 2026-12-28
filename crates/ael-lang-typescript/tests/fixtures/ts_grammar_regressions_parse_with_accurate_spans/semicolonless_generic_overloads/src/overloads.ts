interface A {
  <T>(x: T): T
  <T>(): T
}
export interface AfterOverloads {}
export function afterFn(): void {}
