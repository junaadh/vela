// Run with `--require ./preload_state_first.cjs`.
console.log('main', module.isPreloading, 'isPreloading' in module, Object.keys(module).includes('isPreloading'));
