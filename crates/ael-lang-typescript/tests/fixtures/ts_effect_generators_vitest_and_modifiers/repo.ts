export const applied = Effect.fn(function* (cb) { return cb() })(() => 42);
export const wrapped = Effect.fn(((cb) => cb()))(() => 42);
export const pipeline = Effect.fn("p")({}, value, () => 42);
export class Repo { find = Effect.fn("find")({ self: this }, /* body */ function* () { return this.id }); }