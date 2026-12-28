function call(require: (s: string) => string) { return require('../private/api'); }
function normal() { return require('../private/api'); }
{ require('../private/api'); const { loader: require } = loaders; }
{ let require = loader; (() => require('../private/api'))(); }
function hoisted() { require('../private/api'); if (flag) { var require = loader; } }
function nested() { require('../private/api'); function require() {} }
try {} catch ({ require }) { require('../private/api'); }
const fn = function require() { require('../private/api'); };
const gen = function* require() { require('../private/api'); };
const methods = { require() { require('../private/api'); },
    call(require: Loader) { require('../private/api'); } };
require => require('../private/api');
{ const { require: other } = loaders; require('../private/api'); }