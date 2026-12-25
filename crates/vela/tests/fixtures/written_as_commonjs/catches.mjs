try { require('x') } catch (e) { console.log(e.message) }
setTimeout(() => { try { module } catch (e) { console.log(e.message) } });
