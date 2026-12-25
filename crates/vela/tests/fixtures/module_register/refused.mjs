import { register } from 'node:module';
try { register('data:text/javascript,throw new RangeError("at load")'); } catch (e) { console.log(e.name, e.message); }
try { register('data:text/javascript,export function initialize() { throw new RangeError("at init") }'); } catch (e) { console.log(e.name, e.message); }
try { register('data:text/javascript,let x x'); } catch (e) { console.log(e.name, e.message); }
try { register('data:text/javascript,export function globalPreload() {}'); } catch (e) { console.log(e.name, e.message); }
try { register('./a.mjs', { parentURL: 5 }); } catch (e) { console.log(e.name, e.code); }
try { register('data:text/javascript,', { data() {} }); } catch (e) { console.log(e.name, e.code, e.message); }
try { register(); } catch (e) { console.log(e.name, e.code); }
console.log(register.name, register.length);
