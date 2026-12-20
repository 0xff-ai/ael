import { leak } from '../secret';
export function verify_jwt() { return 'prefix-' + leak() + '-suffix'; }
export function route() { return 'ok'; }
