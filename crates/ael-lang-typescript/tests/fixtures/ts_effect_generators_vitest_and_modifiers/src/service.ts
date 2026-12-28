
    import { Effect } from "effect";
    export const plainGen = function* (x: number) { yield x; };
    export const tracedGen = Effect.fn("Service.traced")(function* (id: string) { return yield* Effect.succeed(id); }, Effect.catchTag("Err", () => Effect.succeed("fallback")));
    export const tracedArrow = Effect.fn("Service.arrow")((x: number) => Effect.succeed(x + 1));
    export const tracedGeneric = Effect.fn("Service.generic")<string>(function* (x: string) { return x; });
    export const tracedWithOpts = Effect.fn("Service.opts", { attributes: { k: "v" } })(function* (id: string) { return id; });
    export const directGen = Effect.fn(function* (a: number) { return a; });
    export const directArrow = Effect.fn((a: number) => Effect.succeed(a));
    export const untracedGen = Effect.fnUntraced(function* (a: number) { return a; });
    export const untracedArrow = Effect.fnUntraced((a: number) => Effect.succeed(a));
    const localEffect = Effect.fn("local")(function* () { return 1; });
    export const genValue = Effect.gen(function* () { return 1; });
    export const otherFn = Other.fn("span")(function* () { return 1; });
    export const curriedOnly = Effect.fn("span");
    export const invalidCurriedUntraced = Effect.fnUntraced("span")(function* () { return 1; });
    export class Repo {
      find = Effect.fn("Repo.find")(function* (id: string) { return id; });
      stream = function* (n: number) { yield n; };
      private secret = Effect.fnUntraced(function* () { return 0; });
    }
    