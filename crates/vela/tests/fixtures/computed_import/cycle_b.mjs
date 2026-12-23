import { a } from './cycle_a.mjs';
export const b = () => a + 'b';
