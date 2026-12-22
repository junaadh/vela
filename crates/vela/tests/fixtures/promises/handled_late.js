const log = []; const p = Promise.reject(1); process.nextTick(() => p.catch((e) => log.push("caught " + e))); module.exports = log;
