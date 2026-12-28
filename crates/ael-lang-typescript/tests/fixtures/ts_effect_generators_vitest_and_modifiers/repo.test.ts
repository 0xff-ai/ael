it.effect.only.only("duplicate", fn);
it.prop.concurrent("invalid", fn);
test.concurrent.sequential("conflict", fn);
describe.skip.skip("ignored", () => it("leaf", fn));
describe.concurrent.only("valid", () => it.concurrent.skip("nested", fn));