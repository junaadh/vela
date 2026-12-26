const made = { url: 'made:x', format: 'module', shortCircuit: true };
export const resolve = (specifier, context, next) => (specifier === made.url ? made : next(specifier, context));
export const load = (url, context, next) =>
  (url === made.url ? { ...made, source: "console.log('eval made'); export const v = 3;" } : next(url, context));
