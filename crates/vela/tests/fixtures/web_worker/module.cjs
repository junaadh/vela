import { value } from './dependency.mjs';
let failed;
try {
  importScripts('data:text/javascript,');
} catch (e) {
  failed = [e.name, e.code, e.message];
}
postMessage({ value, thisIs: typeof this, require: typeof require, url: import.meta.url === location.href, failed });
