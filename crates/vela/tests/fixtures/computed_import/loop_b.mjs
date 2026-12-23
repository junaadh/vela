import { a } from './loop_a.mjs';
try { a; } catch (error) { console.log('loop b', error.name); }
