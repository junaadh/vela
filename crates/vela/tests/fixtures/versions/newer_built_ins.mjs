// Built-ins added in Node 24 and 26: older targets do not have them.
[typeof Math.f16round, typeof Map.prototype.getOrInsert, typeof WeakMap.prototype.getOrInsertComputed].join();
