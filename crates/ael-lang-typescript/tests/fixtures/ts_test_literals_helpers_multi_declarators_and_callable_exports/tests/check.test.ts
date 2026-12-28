const target = 42;
test(target, "trailing string is not a test name");
it(123, "also not a test name");
it("actual test case", () => {});
