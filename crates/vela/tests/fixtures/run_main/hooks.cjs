// Says what the hooks are asked.
const { registerHooks } = require('node:module');
const last = (url) => (url === undefined ? 'none' : url.slice(url.lastIndexOf('/', url.length - 2) + 1));
registerHooks({
  resolve(specifier, context, next) {
    const result = next(specifier, context);
    console.log('resolve', last(specifier), 'from', last(context.parentURL));
    return result;
  },
  load(url, context, next) {
    console.log('load', last(url));
    return next(url, context);
  },
});
