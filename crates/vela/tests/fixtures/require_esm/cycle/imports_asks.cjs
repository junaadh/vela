import('./asks_importer.mjs').catch((error) => {
  console.log(error.message.replaceAll(__dirname, '.'));
  return import('./asks.mjs').catch((again) => console.log(again === error));
});
