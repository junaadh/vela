import { order as o } from './tla2.mjs'; o.push('tla'); export const tla = await new Promise((r) => setTimeout(r, 5, 'waited')); o.push('after'); export { o as order };
