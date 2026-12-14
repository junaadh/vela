import { ReadableStream, readableStreamCancel } from 'node:stream/web';

export { ReadableStream, readableStreamCancel };
const mod = { ReadableStream, readableStreamCancel };
export default mod;
export { mod as 'module.exports' };
