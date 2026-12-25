'use strict';
// A certificate in the messages and the data of a worker comes back as one.
const { Worker, isMainThread, parentPort, workerData } = require('worker_threads');
const { X509Certificate } = require('crypto');

if (!isMainThread) {
  parentPort.once('message', ({ list }) => {
    parentPort.postMessage({
      isCert: workerData instanceof X509Certificate, subject: workerData.subject, same: list[0] === list[1], cert: list[0],
    });
  });
} else {
  const { certs } = require('./tls_chains.json');
  const cert = new X509Certificate(certs.leaf);
  const worker = new Worker(__filename, { workerData: cert });
  worker.once('message', ({ isCert, subject, same, cert: back }) => {
    console.log(isCert, subject, same);
    console.log(back instanceof X509Certificate, back.fingerprint256 === cert.fingerprint256, back.raw.equals(cert.raw));
  });
  worker.postMessage({ list: [cert, cert] });
}
