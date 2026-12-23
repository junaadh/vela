// Helper of stack-names-edges.js: the functions whose frames are printed.
function plain(site) { return site() }
class Parent { run(site) { return site() } static make(site) { return site() } }
class Child extends Parent {}
class Thing { constructor(site) { this.x = site() } }
function shared(site) { return site() }
const api = { method(site) { return site() }, other: shared, cb() { return this.site() }, site: null };
module.exports = { plain, Child, Thing, api };
