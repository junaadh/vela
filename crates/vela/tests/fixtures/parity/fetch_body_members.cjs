// The body members of Request and Response, theirs and shared.
const lines = [];
{
const console = { log: (...parts) => lines.push(parts.map(String).join(' ')) };
const own = (c) => ['body', 'bodyUsed', 'arrayBuffer', 'blob', 'bytes', 'formData', 'json', 'text'].filter((k) => Object.hasOwn(c.prototype, k)).join(); console.log(own(Request)); console.log(own(Response)); const r = new Response('x', { headers: { 'content-type': 'image/svg+xml' } }); console.log(r.bodyUsed, Object.keys(Response.prototype).includes('blob'), Response.prototype.blob !== Request.prototype.blob); console.log(r.blob() instanceof Promise, r.bodyUsed);
}
module.exports = lines.join('\n').trimEnd();
