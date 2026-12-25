// Sessions over streams of JavaScript's, and what is too long to be sent or throws.
const http2 = require('http2');
const { duplexPair } = require('stream');

/** A session over a pair of streams with nothing else that keeps the process alive: what each side is written. */
function pieces(name, options, next) {
  const [clientSide, serverSide] = duplexPair();
  const written = { client: [], server: [] };
  for (const [side, stream] of [['client', clientSide], ['server', serverSide]]) {
    const write = stream._write;
    stream._write = function(chunk, encoding, callback) {
      written[side].push(chunk.length);
      return write.call(this, chunk, encoding, callback);
    };
  }
  const server = http2.createServer(options);
  server.on('stream', (stream) => {
    stream.respond({ ':status': 200 }, { sendDate: false });
    stream.write('one');
    stream.end('three');
  });
  server.emit('connection', serverSide);
  const client = http2.connect('http://localhost', { ...options, createConnection: () => clientSide });
  const request = client.request({ ':method': 'POST', 'x-long': '~'.repeat(20000) });
  const log = [];
  request.on('response', (headers) => log.push('response ' + headers[':status']));
  request.on('data', (chunk) => log.push('data ' + chunk));
  request.on('end', () => log.push('end'));
  request.on('close', () => {
    log.push('close ' + request.rstCode);
    console.log(name, log);
    console.log('client writes', written.client.join());
    console.log('server writes', written.server.join());
    client.destroy();
    next();
  });
  request.end('body');
}

/** The events of a request, until its session is over. */
function events(name, serverOptions, clientOptions, onStream, begin, next) {
  const log = [];
  const server = http2.createServer(serverOptions);
  server.on('stream', (stream, headers) => onStream(stream, log, headers));
  server.listen(0, () => {
    const client = http2.connect('http://localhost:' + server.address().port, clientOptions);
    client.on('error', (error) => log.push('session error ' + error.message));
    client.on('close', () => server.close(() => {
      console.log(name + '\n  ' + log.join('\n  '));
      next();
    }));
    const request = client.request();
    request.on('frameError', (...args) => log.push('frameError ' + args.join()));
    request.on('response', (headers) => log.push('response ' + headers[':status']));
    request.on('error', (error) => log.push('error ' + error.message));
    request.on('close', () => {
      log.push('close ' + request.rstCode);
      client.close();
    });
    begin(request, log);
    request.resume();
  });
}

const steps = [
  (next) => pieces('plain', {}, next),
  (next) => pieces('aligned', { paddingStrategy: http2.constants.PADDING_STRATEGY_ALIGNED }, next),
  (next) => events('long request', {}, { maxSendHeaderBlockLength: 10 }, () => {}, () => {}, next),
  (next) => events('long push', { maxSendHeaderBlockLength: 100 }, {}, (stream, log) => {
    stream.on('frameError', (...args) => log.push('server frameError ' + args.join()));
    stream.pushStream({ ':path': '/' + 'x'.repeat(300) }, (error, pushed) => {
      pushed.on('error', (error) => log.push('pushed error ' + error.message));
      pushed.on('close', () => {
        log.push('pushed close ' + pushed.rstCode);
        stream.respond();
        stream.end();
      });
    });
  }, () => {}, next),
  (next) => events('origin', {}, {}, (stream, log) => {
    for (const origin of ['not a valid url', 'https://example.org/a', 'data:a']) {
      try {
        stream.session.origin(origin);
        log.push('origin ' + origin);
      } catch (error) {
        log.push(error.name + ' ' + error.code + ' ' + error.message + ' ' + error.input);
      }
    }
    stream.respond();
    stream.end();
  }, () => {}, next),
  (next) => {
    const uncaught = [];
    const listener = (error) => uncaught.push(error.message);
    process.on('uncaughtException', listener);
    events('throws', {}, {}, (stream) => {
      stream.respond();
      stream.end('hi');
    }, (request) => {
      request.on('response', () => { throw new Error('in response'); });
      request.on('data', () => { throw new Error('in data'); });
      request.on('end', () => { throw new Error('in end'); });
    }, () => {
      process.off('uncaughtException', listener);
      console.log(uncaught);
      next();
    });
  },
];
const step = () => steps.shift()?.(step);
step();
