import { readFileSync } from 'fs';
import d from 'data:text/javascript,export default 7';
import j from 'data:application/json,{"b":2}' with { type: 'json' };
export default [typeof readFileSync, d, j];
