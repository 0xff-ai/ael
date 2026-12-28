export class Context {
    bodyCache: Record<string, unknown> = {}
    json = (data: unknown) => data
    get res(): string { return "" }
    set res(v: string) {}
}
