import { createRequire } from 'module';
console.log('asks');
createRequire(import.meta.url)('./asks_importer.mjs');
