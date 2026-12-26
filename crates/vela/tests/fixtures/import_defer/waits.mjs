import defer * as cycle from './cycle.mjs';
import { t } from './log.mjs';
console.log('waits start');
await 1;
t('cycle', () => cycle.v);
console.log('waits end');
