import { readFile } from 'node:fs/promises';
import { writeSync } from 'node:fs';
import { parentPort, workerData } from 'node:worker_threads';
writeSync(1, `${typeof import.meta.resolve} ${parentPort} ${workerData}\n`);
export async function resolve(specifier, context, next) {
  writeSync(1, `resolve ${specifier.split('/').pop()} for ${context.parentURL.split('/').pop()}\n`);
  return next(specifier, context);
}
export async function load(url, context, next) {
  const result = await next(url, context);
  return url.endsWith('special.cjs') ? { ...result, source: await readFile(new URL(url)) } : result;
}
