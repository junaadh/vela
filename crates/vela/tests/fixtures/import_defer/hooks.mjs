import { registerHooks } from 'node:module';
import * as hooks from './resolves.mjs';
registerHooks(hooks);
await import('./hooked.mjs');
