globalThis.counted = (globalThis.counted ?? 0) + 1;
import * as plain from './count_dep.mjs?x';
export { plain };
export const url = import.meta.url.split('/').pop();
