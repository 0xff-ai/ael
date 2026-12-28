
    import { describe, it, layer, test } from "@effect/vitest";
    import { Effect } from "effect";
    describe("UserService", () => {
      it.effect("loads user", () => Effect.void);
      it.scoped("acquires resource", () => Effect.void);
      it.live("uses live clock", () => Effect.void);
      it.scopedLive("live scoped", () => Effect.void);
      it.prop("holds invariant", [], () => true);
      it.effect.prop("effect prop", [], () => Effect.void);
      it.scoped.prop("scoped prop", [], () => Effect.void);
      it.live.prop("live prop", [], () => Effect.void);
      it.scopedLive.prop("scoped live prop", [], () => Effect.void);
      it.effect.only("focused effect", () => Effect.void);
      it.scoped.skip("skipped scoped", () => Effect.void);
      it.live.fails("failing live", () => Effect.fail("boom"));
      it.concurrent("parallel test", () => {});
      it.sequential("serial test", () => {});
      test.effect("test effect", () => Effect.void);
      test.scoped("test scoped", () => Effect.void);
      test.live("test live", () => Effect.void);
      test.scopedLive("test scopedLive", () => Effect.void);
      test.effect.prop("test effect prop", [], () => Effect.void);
      test.fails("test fails", () => {});
      it.todo("pending case");
      other.effect("not a test", () => Effect.void);
    });
    describe.concurrent("Concurrent suite", () => { describe.sequential("Inner serial", () => { it.effect("runs inside modifiers", () => Effect.void); }); });
    layer(TestLive)("UserLive layer", (it) => { it.effect("creates user", () => Effect.void); describe.only("Edge cases", () => { it.scoped("rolls back", () => Effect.void); }); });
    it.layer(DbLive)("DbLive suite", (it) => { it.live("pings db", () => Effect.void); it.layer(NestedLive)("Nested layer", (it) => { it.effect("runs nested", () => Effect.void); }); });
    test.layer(CacheLive)("CacheLive suite", (it) => { it.effect("reads cache", () => Effect.void); });
    layer(TestLive)((it) => { it.effect("unnamed layer case", () => Effect.void); });
    