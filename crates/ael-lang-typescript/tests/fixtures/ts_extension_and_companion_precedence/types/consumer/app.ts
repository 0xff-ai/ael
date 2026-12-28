import type { api } from '@';
export type { api } from '@';
import { type Foo, type Bar } from '@';
type T = typeof import('@');
type U = import('@').Foo;