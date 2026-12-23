export const load = (name) => import(name);
export const make = () => new Function('path', 'return import(path)');
export const place = () => new Error('place').stack.split('\n')[1].replace(/^.*\/sub\//, '');
