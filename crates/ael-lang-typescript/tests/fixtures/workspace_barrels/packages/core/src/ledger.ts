export interface Entry { cents: number }
export function post(e: Entry): number { return e.cents; }