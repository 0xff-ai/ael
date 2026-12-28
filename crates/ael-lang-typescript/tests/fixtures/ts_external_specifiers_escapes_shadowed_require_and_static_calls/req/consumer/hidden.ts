import type { require } from 'loader';
declare var require: NodeRequire;
function load(x = require('../private/api')) {
    require('../private/api');
    var require = loader;
}