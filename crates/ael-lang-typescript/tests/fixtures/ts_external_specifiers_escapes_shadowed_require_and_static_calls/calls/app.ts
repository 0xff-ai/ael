async function load() { await import(/* lazy */ './adapter/conninfo'); }
const required = require('./adapter/conninfo');
type T = typeof import('./adapter/conninfo');
type U = import('./adapter/conninfo').ConnInfo;
const ignored = [require(variable, './unrelated'), loader.require('./unrelated')];