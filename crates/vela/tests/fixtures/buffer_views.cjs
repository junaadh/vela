// Which views belong to which buffer, as buffers are moved, resized, shared and collected.
const show = (name, ...values) => console.log(name, ...values);
const lengths = (views) => views.map((view) => view.byteLength).join();
const attempt = (f) => { try { return f(); } catch (error) { return error.name + ': ' + error.message; } };

const a = new ArrayBuffer(16), b = new ArrayBuffer(16);
const of = (buffer) => [new Uint8Array(buffer), new Uint16Array(buffer, 4), new Uint8Array(buffer, 8, 4), new Float64Array(buffer)];
const [ofA, ofB] = [of(a), of(b)];
ofA[0].set([1, 2, 3], 5);
const moved = a.transfer();
show('moved', a.byteLength, a.detached, moved.byteLength, lengths(ofA), lengths(ofB), new Uint8Array(moved).join());
show('again', attempt(() => a.transfer()), attempt(() => new Uint8Array(a)));
show('sizes', moved.transfer(4).byteLength, b.transfer(undefined).byteLength, lengths(ofB), new ArrayBuffer(3).transfer('5').byteLength);
show('fixed', new ArrayBuffer(8, { maxByteLength: 16 }).transfer().maxByteLength, new ArrayBuffer(8, { maxByteLength: 16 }).transferToFixedLength().resizable);
class Own extends ArrayBuffer {}
show('class', new Own(4).transfer().constructor.name, attempt(() => ArrayBuffer.prototype.transfer.call(new SharedArrayBuffer(4))), attempt(() => ArrayBuffer.prototype.transfer.call({})));
show('empty', new ArrayBuffer(0).transfer().byteLength, ArrayBuffer.prototype.transfer.length, ArrayBuffer.prototype.transfer.name);

const grows = new ArrayBuffer(8, { maxByteLength: 32 });
const follows = new Uint8Array(grows), part = new Uint8Array(grows, 4, 4), other = new Uint8Array(b.detached ? 8 : b);
grows.resize(16);
show('grown', lengths([follows, part, other]));
grows.resize(6);
show('shrunk', lengths([follows, part, other]));
grows.resize(8);
show('back', lengths([follows, part, other]));

const small = new Uint8Array([1, 2, 3]);
show('buffer', small.buffer === small.buffer, small.buffer.byteLength, new Uint8Array(small.buffer).join(), new DataView(small.buffer).buffer === small.buffer);
const getter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), 'buffer').get;
show('getter', getter.call(small) === small.buffer, attempt(() => getter.call({}).x), attempt(() => getter.call(new DataView(small.buffer)).x));

const shared = new SharedArrayBuffer(8), same = structuredClone(shared), one = new Uint8Array(shared), two = new Uint8Array(same);
one[3] = 7;
show('shared', two.join(), lengths([one, two]));

// Many, most of them garbage, their places used again.
const kept = [];
let sum = 0;
for (let i = 0; i < 60000; i++) {
  const buffer = new ArrayBuffer(8), first = new Uint8Array(buffer), second = new Uint8Array(buffer, 4);
  first[4] = i;
  if (i % 3 === 0) {
    const next = buffer.transfer();
    if (first.length + second.length !== 0) throw new Error('still there at ' + i);
    sum += new Uint8Array(next)[4];
  }
  if (i % 5000 === 1) kept.push(first, second);
}
show('many', sum, lengths(kept));
for (const view of kept.filter((view, i) => i % 4 === 0 && !view.buffer.detached)) view.buffer.transfer();
show('some moved', lengths(kept));
