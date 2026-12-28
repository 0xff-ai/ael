const impl = () => 1;
export const cast = impl as unknown as T;
export const checked = impl satisfies T;
export const grouped = (() => 2);
export const wrapped = wrap(impl);
export const inline = memo((x: number) => x);
export const data = (1 as number);
export const items = xs.map(x => x);
export const plain = () => 0;
