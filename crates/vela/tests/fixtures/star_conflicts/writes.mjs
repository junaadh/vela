import { run, first } from './stars.mjs';
for (const write of [() => { run = 1; }, () => { first = 1; }]) {
  try { write(); } catch (error) { console.log(error.name, error.message); }
}
