// With `--expose-internals`, an internal module's default export is all it has, as in Node.
import resolve from 'node:internal/modules/esm/resolve';
import errors from 'internal/errors';

const { url, format } = resolve.defaultResolve(new URL('./sync_builtins/other.mjs', import.meta.url));
console.log(url.slice(-10), format, typeof errors.codes.ERR_INVALID_ARG_TYPE, process.features.typescript);
