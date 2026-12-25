import { runMain } from 'node:module';
import './dep.mjs';
console.log('again', import.meta.main);
runMain();
await import('./dep.mjs');
console.log('done');
