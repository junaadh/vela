setTimeout(() => { const error = new Error('uncaught', { cause: new RangeError('why') }); error.extra = { a: 1 }; throw error; }, 1);
