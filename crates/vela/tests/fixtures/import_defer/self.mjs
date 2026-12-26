import defer * as self from './self.mjs';
import { t } from './log.mjs';
console.log('eval self');
export let v = 1;
t('self', () => self.v);
