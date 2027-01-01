const { createHook, AsyncLocalStorage, AsyncResource, executionAsyncId } = require('node:async_hooks');
let made = 0;
const hook = createHook({ init() { made++; } }).enable();
const store = new AsyncLocalStorage();
store.run('ctx', () => setTimeout(() => { console.log(store.getStore(), executionAsyncId() > 0, made > 0); hook.disable(); }, 1));
const resource = new AsyncResource('thing');
resource.runInAsyncScope(() => console.log('scope'));
resource.emitDestroy();
