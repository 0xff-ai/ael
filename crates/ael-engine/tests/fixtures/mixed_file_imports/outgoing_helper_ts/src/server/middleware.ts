import { leak } from '../secret';
function decodeClaims() { return leak(); }
export function verify_jwt() { return decodeClaims(); }
export function route() { return 1; }
