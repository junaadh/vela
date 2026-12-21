# Node's test suite under Vela

Node 26.12.1's test/parallel and test/sequential, run by
`crates/vela/tests/node_suite.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 5179 |
| pass | 2312 |
| skip | 377 |
| fail | 2490 |

## Commonest failures

| tests | reason | e.g. |
|---|---|---|
| 250 | error[AssertionError]: Expected values to be strictly equal: | test-async-wrap-uncaughtexception.js |
| 172 | timed out | test-aborted-util.js |
| 150 | error[AssertionError]: Expected values to be strictly deep-equal: | test-async-wrap-promise-after-enabled.js |
| 150 | needs node flags: --experimental-quic | test-quic-address-validation.mjs |
| 121 | needs node flags: --experimental-vfs | test-vfs-access-modes.js |
| 118 | needs node flags: --experimental-quic --experimental-stream-iter | test-quic-callback-error-onstream-async.mjs |
| 113 | exit code 1 | test-abortsignal-cloneable.js |
| 88 | error[TypeError]: an object has no method '' | test-async-local-storage-weak-asyncwrap-leak.js |
| 70 | error[TypeError]: cannot read properties of undefined (reading '') | test-bootstrap-modules.js |
| 64 | error[AssertionError]: Missing expected exception. | test-child-process-uid-gid.js |
| 61 | error: unexpected argument '' found | test-common-wpt-allowed-rejections.js |
| 54 | needs node flags: --experimental-stream-iter | test-fs-promises-file-handle-pull.js |
| 53 | needs node flags: --experimental-dtls | test-dtls-accessors.mjs |
| 43 | error[AssertionError]: The expression evaluated to a falsy value: | test-async-hooks-destroy-on-gc.js |
| 41 | error[AssertionError]: Missing expected exception (TypeError). | test-child-process-spawn-typeerror.js |
| 35 | error[Error]: Cannot find module '' | test-benchmark-cli.js |
| 35 | error[TypeError]: undefined is not a function | test-compile-cache-api-env.js |
| 27 | AssertionError [ERR_ASSERTION]: Expected values to be strictly equal: | test-abortcontroller-internal.js |
| 24 | error[AssertionError]: function should not have been called at /Users/moosa.junad/Developer/rust/vela/target/node-suite/test/parallel/test-h | test-http-client-abort-completed-keepalive.js |
| 22 | needs node flags: --experimental-bench | test-bench-auto-run.js |
| 22 | needs node flags: --experimental-vm-modules | test-util-inspect-namespace.js |
| 18 | needs node flags: --allow-natives-syntax | test-blocklist-fast-api.js |
| 17 | needs node flags: --permission --allow-fs-read=* | test-permission-child-process-cli.js |
| 14 | TypeError: cannot read properties of undefined (reading '') | test-diagnostics-channel-web-locks.js |
| 14 | error[AssertionError]: error: unexpected argument '' found | test-bench-cli-ack.js |
| 12 | error[Error]: underlying socket is not connected | test-double-tls-client.js |
| 10 | error[AssertionError]: Test should have aborted but instead exited with exit code N and signal null | test-domain-no-error-handler-abort-on-uncaught-0.js |
| 10 | needs node flags: --permission --allow-fs-read=* --allow-child-process | test-permission-drop-diagnostics-channel.js |
| 9 | AssertionError [ERR_ASSERTION]: Expected values to be strictly deep-equal: | test-assert.js |
| 9 | error[TypeError]: a class has no method '' | test-module-globalpaths-nodepath.js |
| 9 | needs node flags: --inspect=0 --experimental-network-inspection | test-inspector-network-arbitrary-data.js |
| 8 | error[AssertionError]: Missing expected exception (RangeError). | test-crypto-dh-errors.js |
| 8 | error[Error]: No such binding: crypto | test-crypto-fips.js |
| 8 | error[Error]: No such binding: fs | test-fs-existssync-memleak-longpath.js |
| 7 | error[TypeError]: cannot read properties of null (reading '') | test-child-process-cwd.js |
| 7 | needs node flags: --experimental-web-worker | test-webworker-blob-module-url.js |
| 6 | error[AssertionError]: Missing expected exception (Error). | test-child-process-stdio.js |
| 6 | error[AssertionError]: ifError got unwanted exception: The argument '' is invalid. Received { | test-crypto-keygen-async-encrypted-private-key.js |
| 6 | error[DataCloneError]: Transfer list contains a non-transferable object. | test-structuredClone-global.js |
| 6 | error[Error]: - stderr did not match expectation, checker throws: | test-compile-cache-dynamic-import.js |
| 6 | error[TypeError]: The property '' is invalid. Received '' | test-crypto-jwk-raw-validation.js |
| 6 | needs node flags: --experimental-shadow-realm | test-shadow-realm-allowed-builtin-modules.js |
| 5 | AssertionError [ERR_ASSERTION]: The expression evaluated to a falsy value: | test-runner-coverage.js |
| 5 | error: the module '' has no export named '' | test-error-value-type-detection.mjs |
| 5 | error[AssertionError]: Expected "" not to be reference-equal to "": | test-crypto-subtle-cross-realm.js |
| 5 | error[AssertionError]: Expected "" to be reference-equal to "": | test-dns-promises-exists.js |
| 5 | error[Error]: EADDRINUSE: address already in use, bind | test-child-process-dgram-reuseport.js |
| 5 | error[Error]: ENOENT: no such file or directory, open '' | test-cli-node-cli-manpage-env-vars.mjs |
| 5 | error[Error]: kaboom | test-http-outgoing-message-capture-rejection.js |
| 5 | needs node flags: --abort-on-uncaught-exception | test-process-exception-capture-should-abort-on-uncaught.js |
| 5 | needs node flags: --permission --allow-fs-read=* --allow-fs-write=* --allow-child-process | test-permission-fs-read-entrypoint.js |
| 4 | AssertionError [ERR_ASSERTION]: error: unexpected argument '' found | test-permission-audit-addons-does-not-deny.js |
| 4 | error[AssertionError]: Expected "" to be strictly unequal to: N | test-async-hooks-enable-before-promise-resolve.js |
| 4 | error[AssertionError]: Missing expected rejection. | test-dns-lookupService-promises.js |
| 4 | error[AssertionError]: ifError got unwanted exception: The argument '' must be a supported key type. Received '' | test-crypto-keygen-async-dsa-key-object.js |
| 4 | error[NotSupportedError]: Unsupported algorithm: ECDSA | test-webcrypto-cryptokey-hidden-slots.js |
| 4 | error[NotSupportedError]: Unsupported algorithm: RSA-PSS | test-webcrypto-rsa-exponent-length.js |
| 4 | error[NotSupportedError]: Unsupported key format: pkcsN | test-webcrypto-derivebits-cfrg.js |
| 4 | error[NotSupportedError]: Unsupported key format: raw-secret | test-webcrypto-encrypt-decrypt-aes.js |
| 4 | error[TypeError]: The "" argument must be of type string or an instance of Buffer, TypedArray, DataView, ArrayBuffer, KeyObject, or Object.  | test-crypto-async-sign-verify.js |

## By module

| module | pass | of |
|---|---|---|
| http | 317 | 429 |
| fs | 319 | 389 |
| http2 | 90 | 290 |
| quic | 0 | 268 |
| tls | 83 | 240 |
| stream | 168 | 232 |
| net | 99 | 174 |
| crypto | 37 | 169 |
| worker | 42 | 152 |
| vfs | 0 | 123 |
| child | 66 | 121 |
| repl | 60 | 109 |
| process | 43 | 104 |
| vm | 61 | 104 |
| zlib | 33 | 90 |
| cluster | 42 | 88 |
| runner | 29 | 85 |
| webcrypto | 7 | 85 |
| debugger | 0 | 83 |
| dgram | 50 | 83 |
| permission | 2 | 80 |
| inspector | 2 | 79 |
| buffer | 64 | 75 |
| diagnostics | 43 | 72 |
| whatwg | 37 | 72 |
| https | 35 | 70 |
| timers | 55 | 61 |
| async | 41 | 56 |
| dtls | 0 | 53 |
| domain | 28 | 50 |
| module | 13 | 38 |
| util | 25 | 37 |
| perf | 8 | 34 |
| dns | 5 | 32 |
| eslint | 0 | 31 |
| internal | 15 | 30 |
| snapshot | 0 | 29 |
| stream2 | 28 | 29 |
| bench | 0 | 28 |
| event | 28 | 28 |
| require | 14 | 25 |
| v8 | 4 | 24 |
| cli | 5 | 23 |
| compile | 0 | 23 |
| sqlite | 0 | 23 |
| console | 22 | 22 |
| readline | 19 | 22 |
| promise | 16 | 20 |
| trace | 0 | 18 |
| fastutf8stream | 14 | 17 |
| path | 16 | 17 |
| performance | 7 | 15 |
| url | 15 | 15 |
| assert | 11 | 14 |
| webstreams | 4 | 14 |
| common | 5 | 13 |
| heap | 0 | 12 |
| watch | 1 | 12 |
| cpu | 0 | 11 |
| pipe | 8 | 11 |
| stdin | 8 | 11 |
| next | 9 | 10 |
| shadow | 0 | 10 |
| errors | 7 | 9 |
| events | 9 | 9 |
| global | 7 | 9 |
| file | 7 | 8 |
| os | 7 | 8 |
| stdout | 5 | 7 |
| webworker | 0 | 7 |
| error | 1 | 6 |
| gc | 0 | 6 |
| node | 0 | 6 |
| eventtarget | 3 | 5 |
| heapdump | 0 | 5 |
| icu | 0 | 5 |
| listen | 0 | 5 |
| readable | 5 | 5 |
| signal | 4 | 5 |
| socket | 1 | 5 |
| stdio | 4 | 5 |
| webstream | 1 | 5 |
| abortsignal | 1 | 4 |
| blob | 3 | 4 |
| cwd | 3 | 4 |
| diagnostic | 0 | 4 |
| inspect | 0 | 4 |
| preload | 2 | 4 |
| promises | 2 | 4 |
| querystring | 4 | 4 |
| source | 0 | 4 |
| stream3 | 4 | 4 |
| string | 4 | 4 |
| uv | 0 | 4 |
| wrap | 4 | 4 |
| benchmark | 0 | 3 |
| blocklist | 0 | 3 |
| debug | 0 | 3 |
| disable | 0 | 3 |
| dotenv | 0 | 3 |
| eval | 1 | 3 |
| filehandle | 1 | 3 |
| microtask | 3 | 3 |
| parse | 0 | 3 |
| performanceobserver | 1 | 3 |
| primordials | 1 | 3 |
| set | 0 | 3 |
| startup | 0 | 3 |
| tcp | 3 | 3 |
| tty | 2 | 3 |
| urlpattern | 0 | 3 |
| warn | 0 | 3 |
| web | 0 | 3 |
| abortcontroller | 0 | 2 |
| als | 0 | 2 |
| config | 0 | 2 |
| dlopen | 0 | 2 |
| domexception | 2 | 2 |
| double | 0 | 2 |
| env | 1 | 2 |
| esm | 0 | 2 |
| eventsource | 1 | 2 |
| exception | 2 | 2 |
| fetch | 1 | 2 |
| force | 0 | 2 |
| handle | 1 | 2 |
| heapsnapshot | 0 | 2 |
| intl | 0 | 2 |
| memory | 1 | 2 |
| messaging | 0 | 2 |
| mime | 2 | 2 |
| no | 1 | 2 |
| npm | 0 | 2 |
| openssl | 0 | 2 |
| outgoing | 2 | 2 |
| queue | 0 | 2 |
| release | 0 | 2 |
| sea | 0 | 2 |
| structuredClone | 0 | 2 |
| sync | 1 | 2 |
| temporal | 0 | 2 |
| throw | 0 | 2 |
| tick | 0 | 2 |
| ttywrap | 1 | 2 |
| uncaught | 2 | 2 |
| unhandled | 1 | 2 |
| websocket | 0 | 2 |
| webstorage | 1 | 2 |
| windows | 0 | 2 |
| abort | 1 | 1 |
| aborted | 0 | 1 |
| accessor | 0 | 1 |
| arm | 1 | 1 |
| asyncresource | 1 | 1 |
| atomics | 1 | 1 |
| bad | 1 | 1 |
| bash | 0 | 1 |
| beforeexit | 1 | 1 |
| binding | 0 | 1 |
| bootstrap | 0 | 1 |
| broadcastchannel | 0 | 1 |
| btoa | 1 | 1 |
| c | 0 | 1 |
| client | 1 | 1 |
| code | 0 | 1 |
| compression | 0 | 1 |
| constants | 0 | 1 |
| corepack | 0 | 1 |
| coverage | 0 | 1 |
| cppheap | 0 | 1 |
| data | 0 | 1 |
| datetime | 0 | 1 |
| delayed | 1 | 1 |
| deprecation | 1 | 1 |
| destroy | 0 | 1 |
| diff | 1 | 1 |
| directory | 0 | 1 |
| dsa | 0 | 1 |
| dummy | 0 | 1 |
| duplex | 1 | 1 |
| emit | 1 | 1 |
| err | 0 | 1 |
| eventemitter | 0 | 1 |
| experimental | 0 | 1 |
| external | 0 | 1 |
| ffi | 0 | 1 |
| fileurltopathbuffer | 0 | 1 |
| finalization | 1 | 1 |
| find | 0 | 1 |
| fixed | 1 | 1 |
| freelist | 0 | 1 |
| freeze | 0 | 1 |
| get | 0 | 1 |
| h2 | 0 | 1 |
| h2leak | 0 | 1 |
| hash | 0 | 1 |
| init | 1 | 1 |
| instanceof | 1 | 1 |
| is | 0 | 1 |
| js | 1 | 1 |
| kill | 1 | 1 |
| macos | 1 | 1 |
| mark | 1 | 1 |
| math | 1 | 1 |
| max | 0 | 1 |
| messagechannel | 1 | 1 |
| messageevent | 0 | 1 |
| messageport | 0 | 1 |
| mock | 1 | 1 |
| navigator | 1 | 1 |
| nodeeventtarget | 1 | 1 |
| options | 0 | 1 |
| package | 0 | 1 |
| pending | 0 | 1 |
| primitive | 0 | 1 |
| priority | 0 | 1 |
| punycode | 1 | 1 |
| quotaexceedederror | 0 | 1 |
| ref | 1 | 1 |
| regression | 1 | 1 |
| resolution | 0 | 1 |
| resource | 1 | 1 |
| safe | 0 | 1 |
| security | 0 | 1 |
| setproctitle | 0 | 1 |
| sigint | 1 | 1 |
| socketaddress | 0 | 1 |
| spawn | 0 | 1 |
| stack | 1 | 1 |
| strace | 0 | 1 |
| streams | 1 | 1 |
| stringbytes | 1 | 1 |
| sys | 1 | 1 |
| testpy | 0 | 1 |
| tojson | 1 | 1 |
| tracing | 0 | 1 |
| tz | 0 | 1 |
| unicode | 0 | 1 |
| utf8 | 1 | 1 |
| validators | 1 | 1 |
| wasm | 0 | 1 |
| weakref | 0 | 1 |
| webapi | 1 | 1 |
| without | 0 | 1 |
| write | 0 | 1 |
| x509 | 0 | 1 |
