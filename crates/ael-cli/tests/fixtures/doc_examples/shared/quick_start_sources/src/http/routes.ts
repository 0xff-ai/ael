import { append } from "../storage/wal";

export function handle(body: string): void {
  append(body);
}
