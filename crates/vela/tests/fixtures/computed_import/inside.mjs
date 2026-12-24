import * as shared from './inside_dep.mjs';
let count = 0;
export { count, count as again };
export default class {
  valueOf() {
    return 45;
  }
}
const own = import('./inside.mjs');
const deps = [import('./inside_dep.mjs'), import('./inside_dep.mjs')];
export const isPromise = [own, ...deps].map(promise => promise instanceof Promise);
export async function look() {
  const self = await own;
  const [first, second] = await Promise.all(deps);
  const before = self.count;
  count++;
  return [Object.keys(self), new self.default().valueOf(), self.default.name, before, self.count, self.again, first === second, first === shared, first];
}
