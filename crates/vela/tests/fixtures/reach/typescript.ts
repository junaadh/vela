import { StringDecoder } from 'node:string_decoder';
import { hostname, cpus, platform } from 'node:os';
import { performance, PerformanceObserver } from 'node:perf_hooks';
import dgram from 'node:dgram';
import diagnostics from 'node:diagnostics_channel';
interface Shape { area(): number }
class Square implements Shape { private side: number; constructor(side: number) { this.side = side; } area(): number { return this.side ** 2; } }
console.log(new Square(3).area(), new StringDecoder('utf8').write(Buffer.from([0xc3, 0xa9])), hostname().length > 0, cpus().length > 0, platform().length > 0);
new PerformanceObserver((list, observer) => { console.log(list.getEntries().length); observer.disconnect(); }).observe({ entryTypes: ['mark'] });
performance.mark('m');
diagnostics.subscribe('reach', (message) => console.log(message));
diagnostics.channel('reach').publish('heard');
const socket = dgram.createSocket('udp4');
socket.on('message', (message) => { console.log(String(message)); socket.close(); });
socket.bind(0, '127.0.0.1', () => socket.send('udp', socket.address().port, '127.0.0.1'));
