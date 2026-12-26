import { t, log } from './log.mjs';
import './dep.mjs';
import defer * as uses from './uses.mjs';
import defer * as back from './back.mjs';
log('main');
export const k = 9;
t('uses', () => uses.x);
t('back', () => back.own);
setTimeout(() => t('back later', () => back.own), 1);
