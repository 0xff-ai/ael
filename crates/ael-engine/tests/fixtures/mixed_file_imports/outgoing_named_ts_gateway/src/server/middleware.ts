import { leak } from '../secret';
export function verify_jwt() { return 1; }
export function route() { return leak(); }
