import { readFile } from 'fs';
import * as path from 'node:path';
export { join } from 'node:path';
export * as util from 'node:util';
export const read = () => readFile;
export const sep = () => path.sep;
export let count = 0;
export function named() {}
