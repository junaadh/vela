process.on('uncaughtException', (error) => console.log(error.message.slice(0, 18), error.code));
