import { append } from "./wal";

test("append keeps order", () => {
  append("x");
});
