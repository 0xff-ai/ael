
    import { dep } from './dep';
    export const DEFAULT_PORT = 8080;
    export let activeCount = 0;
    export const runArrow = (x: number): number => x + 1;
    export interface Store { get(k: string): string; }
    export type Key = string;
    export enum Status { Ready, Closed }
    export class Engine {
        constructor() {}
        public start(): void {}
        private stop(): void {}
        #secret(): void {}
    }
    