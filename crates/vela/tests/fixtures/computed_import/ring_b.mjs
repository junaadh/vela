import { a } from './ring_a.mjs';
try { a; } catch (error) { console.log('ring b', error.name); }
