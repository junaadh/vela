// node:zlib's ZIP archives, against Node.
const zlib = require('zlib');
const fs = require('fs');
const os = require('os');
const path = require('path');
process.removeAllListeners('warning');
process.on('warning', (w) => console.log('warning', w.name, w.message));

const when = new Date(2024, 0, 2, 3, 4, 6);
const collect = async (stream) => Buffer.concat(await stream.toArray());

async function caught(label, run) {
  try {
    console.log(label, await run());
  } catch (e) {
    console.log(label, e.name, e.code, e.message.replace(os.tmpdir(), 'TMP'));
  }
}

async function main() {
  console.log(Object.keys(zlib).filter((k) => /zip|Zip/.test(k) && !/^[a-z]*[gu]n?zip/i.test(k)).sort());
  const entries = [
    await zlib.ZipEntry.create('a.txt', Buffer.from('a'.repeat(100)), { modified: when }),
    zlib.ZipEntry.createSync('dir/', Buffer.alloc(0), { modified: when }),
    zlib.ZipEntry.createSync('dir/b.bin', Buffer.from([1, 2, 3]), { modified: when, method: 'store' }),
    zlib.ZipEntry.createStream('s.txt', (async function* () { yield Buffer.from('streamed '.repeat(5)); })(), { modified: when }),
    zlib.ZipEntry.createSymlink('link', 'a.txt', { modified: when }),
  ];
  console.log(entries[0] instanceof zlib.ZipEntry, zlib.ZipEntry.name);
  const archive = await collect(zlib.createZipArchive(entries, 'the comment'));
  console.log(archive.length, zlib.crc32(archive));
  for (const e of zlib.ZipEntry.read(archive)) {
    console.log(e.name, e.method, e.size, e.compressedSize, e.crc32, e.mode, e.isFile, e.isDirectory, e.isSymlink, e.contentSync().toString().slice(0, 12));
  }
  const buffer = new zlib.ZipBuffer(archive);
  console.log(buffer.comment, buffer.size, buffer.has('a.txt'), [...buffer.keys()].join());
  buffer.delete('link');
  buffer.addSync('new.txt', Buffer.from('new'), { modified: when });
  console.log(buffer.toBufferSync().length);

  const file = path.join(os.tmpdir(), `vela-zip-${process.pid}.zip`);
  fs.writeFileSync(file, archive);
  const zip = await zlib.ZipFile.open(file, { writable: true });
  console.log(zip.size, String(await (await zip.get('a.txt')).content()).length);
  await zip.add('c.txt', Buffer.from('c'.repeat(50)), { modified: when });
  await zip.delete('dir/b.bin');
  const chunks = [];
  for await (const chunk of await zip.stream('s.txt')) chunks.push(chunk);
  console.log(Buffer.concat(chunks).length);
  await caught('missing', () => zip.get('nope'));
  await zip.compact();
  await zip.close();
  const again = zlib.ZipFile.openSync(file);
  console.log([...again.keys()].join(), again.getSync('c.txt').contentSync().length);
  await caught('not writable', () => again.addSync('x', Buffer.from('x')));
  again.closeSync();

  // What a stranger's archive may do.
  const lying = Buffer.from(archive);
  const central = lying.indexOf(Buffer.from([0x50, 0x4b, 1, 2]));
  lying.writeUInt32LE(5, central + 24);
  await caught('size lies', () => [...zlib.ZipEntry.read(lying)][0].contentSync().length);
  await caught('too large', () => [...zlib.ZipEntry.read(archive)][0].contentSync({ maxSize: 10 }).length);
  zlib.setMaxZipContentSize(20);
  await caught('module cap', () => [...zlib.ZipEntry.read(archive)][0].contentSync().length);
  console.log(zlib.getMaxZipContentSize());
  await caught('not an archive', () => [...zlib.ZipEntry.read(Buffer.alloc(64))].length);
  await caught('name', () => zlib.ZipEntry.createSync('', Buffer.alloc(0)));
  fs.unlinkSync(file);

  const { ZipBuffer, createZipArchive } = await import('node:zlib');
  console.log(typeof ZipBuffer, typeof createZipArchive);
}
main();
