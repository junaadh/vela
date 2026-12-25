exports.named = 'n'; exports.other = function () { return typeof require + __filename.slice(-7) + this.named; }; exports.lazy = () => import('./live.mjs');
