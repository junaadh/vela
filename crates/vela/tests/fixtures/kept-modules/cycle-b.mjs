import { a, moved } from './cycle-a.mjs'; const seen = typeof a + moved(); export const b = () => 'b' + typeof a + seen;
