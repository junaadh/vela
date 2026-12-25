export const resolve = (specifier, context, next) => specifier.endsWith('/absent') ? { url: 'virtual:main', shortCircuit: true } : next(specifier, context);
export const load = (url, context, next) => url === 'virtual:main' ?
  { format: 'module', source: 'import { b } from "data:text/javascript,export const b = 2"; console.log("no file", b);', shortCircuit: true } :
  next(url, context);
