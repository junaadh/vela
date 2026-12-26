// The files a program loads, as it tells a parent that watches them (the test runner's --watch).
import { fork } from 'node:child_process';
import { basename } from 'node:path';

const told = new Set();
const child = fork(new URL('./watch_reports/main.mjs', import.meta.url), { env: { ...process.env, WATCH_REPORT_DEPENDENCIES: '1' } });
child.on('message', (message) => {
  for (const file of [message['watch:require'] ?? [], message['watch:import'] ?? []].flat()) told.add(basename(file));
});
child.on('close', (code) => console.log(code, [...told].filter((name) => /^[a-z]+\.[cm]js$/.test(name)).sort().join(' ')));
