// The entry of a program run with `--entry-url`.
import { Worker, isMainThread } from 'node:worker_threads';
import required from './required.cjs';

console.log(import.meta.url.slice(import.meta.url.lastIndexOf('/')), import.meta.main, required, process.argv.slice(1));
const code = 'console.log("worker", import.meta.main, process.argv.length)';
if (isMainThread) new Worker(new URL(`data:text/javascript,${encodeURIComponent(code)}`));
