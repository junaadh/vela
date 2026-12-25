console.log('again', require.main === module);
if (!globalThis.ran) {
  globalThis.ran = true;
  require('node:module').runMain();
}
