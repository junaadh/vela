// process.env is an object with interceptors, not a Proxy.
const util = require('util');
const out = [];
const show = (name, f) => { try { out.push(name + ' ' + String(f())); } catch (error) { out.push(name + ' threw ' + error.name + ' ' + error.message); } };
const env = process.env;
env.VELA_TEST = 5;
show('isProxy', () => util.types.isProxy(env));
show('showProxy', () => util.inspect(env, { showProxy: true }).slice(0, 1));
show('a proxy', () => util.types.isProxy(new Proxy({}, {})) + util.inspect(new Proxy({}, {}), { showProxy: true }));
show('proxy of env', () => util.types.isProxy(new Proxy(env, {})));
show('clone', () => { const c = structuredClone(env); return c.VELA_TEST + Object.keys(c).length === '5' + Object.keys(env).length && Object.getPrototypeOf(c) === Object.prototype; });
show('inside', () => structuredClone({ env }).env.VELA_TEST);
show('clone proxy', () => structuredClone(new Proxy({}, {})));
show('tag', () => Object.prototype.toString.call(env));
module.exports = out.join('\n');
