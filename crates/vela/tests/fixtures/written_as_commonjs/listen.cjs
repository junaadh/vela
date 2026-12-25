process.on('uncaughtException', (error, origin) => {
  console.log(origin, error?.name, error?.code, error?.message, Object.keys(Object(error)), String(error?.stack).split('\n    at')[0]);
});
