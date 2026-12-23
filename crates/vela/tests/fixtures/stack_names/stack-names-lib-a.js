// Helper of stack-names-edges.js: calls into the second required file.
const b = require("./stack-names-lib-b.js");
module.exports = {
  callMethod(site) { return b.api.method(site) },
  callClass(site) { return new b.Child().run(site) },
  callStatic(site) { return b.Child.make(site) },
  callNew(site) { return new b.Thing(site) },
  callPlain(site) { return b.plain(site) },
  callRenamed(site) { return b.api.other(site) },
  callEach(site) { return [1].map(b.api.cb, b.api) },
};
