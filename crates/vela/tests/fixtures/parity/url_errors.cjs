// The error of Node's native URL parser: a TypeError whose stack does not name its code.
const { pathToFileURL } = require('url');
const { inspect } = require('util');
const show = (run) => {
  try {
    run();
  } catch (error) {
    const stack = error.stack.split('\n').slice(0, 3).map((line) => line.replace(/\(.*\)$|[^ ]*url_errors.*$/, '').trim());
    return [String(error), Object.keys(error), error.input, error.base, stack, Object.hasOwn(error, 'name'),
      Object.getPrototypeOf(error) === TypeError.prototype, inspect(error).replace(/\n    at .*/g, '')];
  }
};
module.exports = JSON.stringify([
  show(function alone() { new URL('x'); }),
  show(function based() { new URL('x', 'y:'); }),
  show(function onURL() { new URL('http://a b', new URL('http://a')); }),
  show(function file() { pathToFileURL('\\\\a b\\c', { windows: true }); }),
], null, 1);
