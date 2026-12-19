# Node's test suite under Vela

Node 26.12.1's test/parallel and test/sequential, run by
`crates/vela/tests/node_suite.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 5179 |
| pass | 1865 |
| skip | 372 |
| fail | 2942 |

## Commonest failures

| tests | reason | e.g. |
|---|---|---|
| 304 | error[AssertionError]: Expected values to be strictly equal: | test-async-hooks-promise-enable-disable.js |
| 201 | timed out | test-aborted-util.js |
| 154 | error[AssertionError]: Expected values to be strictly deep-equal: | test-async-hooks-correctly-switch-promise-hook.js |
| 150 | needs node flags: --experimental-quic | test-quic-address-validation.mjs |
| 139 | error[TypeError]: an object has no method '' | test-async-local-storage-run-scope.js |
| 121 | needs node flags: --experimental-vfs | test-vfs-access-modes.js |
| 118 | needs node flags: --experimental-quic --experimental-stream-iter | test-quic-callback-error-onstream-async.mjs |
| 117 | exit code 1 | test-async-hooks-disable-during-promise.js |
| 92 | error[TypeError]: cannot read properties of undefined (reading '') | test-async-hooks-promise.js |
| 83 | error[AssertionError]: Missing expected exception. | test-async-local-storage-bind.js |
| 62 | error[Error]: Cannot find module '' | test-async-hooks-enabledhooksexits.js |
| 59 | error: unexpected argument '' found | test-common-wpt-allowed-rejections.js |
| 54 | needs node flags: --experimental-stream-iter | test-fs-promises-file-handle-pull.js |
| 53 | needs node flags: --experimental-dtls | test-dtls-accessors.mjs |
| 48 | error[AssertionError]: The expression evaluated to a falsy value: | test-async-hooks-destroy-on-gc.js |
| 47 | error[AssertionError]: Missing expected exception (TypeError). | test-child-process-reject-null-bytes.js |
| 40 | error[AssertionError]: function should not have been called at /Users/moosa.junad/Developer/rust/vela/target/node-suite/test/parallel/test-h | test-http-client-abort-completed-keepalive.js |
| 40 | error[TypeError]: undefined is not a function | test-blob-file-backed.js |
| 39 | error: a getter or setter cannot run here | test-fs-promises-file-handle-read-worker.js |
| 37 | error[Error]: vela: node:repl is not ported yet (start) | test-repl-autolibs.js |
| 25 | error[Error]: '' cannot be required: it is not a JavaScript module | test-repl-async-iife.js |
| 25 | error[Error]: listen EINVAL ../../../../../../../private/var/folders/nl/ptcjNynnNcNqjNx_qxzghpfvNkN/T/vela-node-suite-N/N-test_parallel_test | test-child-process-server-close.js |
| 23 | error[ReferenceError]: SharedArrayBuffer is not defined | test-async-hooks-worker-asyncfn-terminate-4.js |
| 22 | AssertionError [ERR_ASSERTION]: Expected values to be strictly equal: | test-abortcontroller-internal.js |
| 22 | needs node flags: --experimental-bench | test-bench-auto-run.js |
| 22 | needs node flags: --experimental-vm-modules | test-util-inspect-namespace.js |
| 18 | error[TypeError]: a class has no method '' | test-crypto-dep0204.js |
| 18 | needs node flags: --allow-natives-syntax | test-blocklist-fast-api.js |
| 17 | error[AssertionError]: ifError got unwanted exception: The argument '' is invalid. Received { | test-crypto-keygen-async-dsa.js |
| 17 | needs node flags: --permission --allow-fs-read=* | test-permission-child-process-cli.js |
| 14 | error[AssertionError]: error: unexpected argument '' found | test-bench-cli-ack.js |
| 13 | TypeError: cannot read properties of undefined (reading '') | test-zlib-zip-coverage.js |
| 12 | error[Error]: underlying socket is not connected | test-double-tls-client.js |
| 10 | AssertionError [ERR_ASSERTION]: Expected values to be strictly deep-equal: | test-assert.js |
| 10 | error[AssertionError]: Missing expected exception (Error). | test-child-process-fork-stdio.js |
| 10 | error[AssertionError]: Test should have aborted but instead exited with exit code N and signal null | test-domain-no-error-handler-abort-on-uncaught-0.js |
| 10 | error[TypeError]: The argument '' is invalid. Received '' | test-crypto-async-sign-verify.js |
| 10 | needs node flags: --permission --allow-fs-read=* --allow-child-process | test-permission-drop-diagnostics-channel.js |
| 9 | error[AssertionError]: Missing expected exception (RangeError). | test-async-hooks-asyncresource-constructor.js |
| 9 | needs node flags: --inspect=0 --experimental-network-inspection | test-inspector-network-arbitrary-data.js |
| 8 | error[Error]: No such binding: crypto | test-crypto-fips.js |
| 8 | error[Error]: No such binding: fs | test-fs-existssync-memleak-longpath.js |
| 7 | Error: vela: node:repl is not ported yet (start) | test-repl-completion-on-getters-disabled.js |
| 7 | error[AssertionError]: ifError got unwanted exception: The argument '' is invalid. Received '' | test-crypto-keygen-async-dsa-key-object.js |
| 7 | error[TypeError]: The property '' is invalid. Received '' | test-crypto-jwk-raw-validation.js |
| 7 | error[TypeError]: cannot read properties of null (reading '') | test-child-process-cwd.js |
| 7 | needs node flags: --experimental-web-worker | test-webworker-blob-module-url.js |
| 6 | error: the module '' has no export named '' | test-error-value-type-detection.mjs |
| 6 | error[AssertionError]: Expected "" to be reference-equal to "": | test-dns-promises-exists.js |
| 6 | error[Error]: - stderr did not match expectation, checker throws: | test-compile-cache-dynamic-import.js |
| 6 | needs node flags: --experimental-shadow-realm | test-shadow-realm-allowed-builtin-modules.js |
| 5 | AssertionError [ERR_ASSERTION]: The expression evaluated to a falsy value: | test-runner-coverage.js |
| 5 | error: No such file or directory (os error N) | test-benchmark-compare.js |
| 5 | error[AssertionError]: The input did not match the regular expression /The "" argument must be of type function/. Input: | test-promise-hook-create-hook.js |
| 5 | error[Error]: Cannot find module: a built-in module Vela has not ported yet | test-diff.js |
| 5 | error[Error]: EADDRINUSE: address already in use, bind | test-child-process-dgram-reuseport.js |
| 5 | error[Error]: ENOENT: no such file or directory, open '' | test-cli-node-cli-manpage-env-vars.mjs |
| 5 | error[Error]: kaboom | test-http-outgoing-message-capture-rejection.js |
| 5 | error[TypeError]: Class extends value undefined is not a constructor or null | test-errors-systemerror-stackTraceLimit-custom-setter.js |
| 5 | error[TypeError]: The argument '' is invalid. Received { | test-crypto-keygen-promisify.js |

## By module

| module | pass | of |
|---|---|---|
| http | 171 | 429 |
| fs | 314 | 389 |
| http2 | 74 | 290 |
| quic | 0 | 268 |
| tls | 58 | 240 |
| stream | 164 | 232 |
| net | 92 | 174 |
| crypto | 21 | 169 |
| worker | 37 | 152 |
| vfs | 0 | 123 |
| child | 59 | 121 |
| repl | 6 | 109 |
| process | 39 | 104 |
| vm | 24 | 104 |
| zlib | 32 | 90 |
| cluster | 38 | 88 |
| runner | 25 | 85 |
| webcrypto | 4 | 85 |
| debugger | 0 | 83 |
| dgram | 50 | 83 |
| permission | 2 | 80 |
| inspector | 1 | 79 |
| buffer | 57 | 75 |
| diagnostics | 39 | 72 |
| whatwg | 37 | 72 |
| https | 27 | 70 |
| timers | 49 | 61 |
| async | 18 | 56 |
| dtls | 0 | 53 |
| domain | 28 | 50 |
| module | 12 | 38 |
| util | 19 | 37 |
| perf | 7 | 34 |
| dns | 5 | 32 |
| eslint | 0 | 31 |
| internal | 14 | 30 |
| snapshot | 0 | 29 |
| stream2 | 27 | 29 |
| bench | 0 | 28 |
| event | 28 | 28 |
| require | 13 | 25 |
| v8 | 4 | 24 |
| cli | 3 | 23 |
| compile | 0 | 23 |
| sqlite | 0 | 23 |
| console | 21 | 22 |
| readline | 19 | 22 |
| promise | 2 | 20 |
| trace | 0 | 18 |
| fastutf8stream | 14 | 17 |
| path | 16 | 17 |
| performance | 7 | 15 |
| url | 15 | 15 |
| assert | 10 | 14 |
| webstreams | 3 | 14 |
| common | 5 | 13 |
| heap | 0 | 12 |
| watch | 0 | 12 |
| cpu | 0 | 11 |
| pipe | 3 | 11 |
| stdin | 8 | 11 |
| next | 8 | 10 |
| shadow | 0 | 10 |
| errors | 2 | 9 |
| events | 9 | 9 |
| global | 5 | 9 |
| file | 7 | 8 |
| os | 6 | 8 |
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
| signal | 2 | 5 |
| socket | 1 | 5 |
| stdio | 4 | 5 |
| webstream | 1 | 5 |
| abortsignal | 1 | 4 |
| blob | 1 | 4 |
| cwd | 3 | 4 |
| diagnostic | 0 | 4 |
| inspect | 0 | 4 |
| preload | 2 | 4 |
| promises | 0 | 4 |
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
| primordials | 0 | 3 |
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
| mime | 0 | 2 |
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
| atomics | 0 | 1 |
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
| diff | 0 | 1 |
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
| init | 0 | 1 |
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
| navigator | 0 | 1 |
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
| stringbytes | 0 | 1 |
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
| webapi | 0 | 1 |
| without | 0 | 1 |
| write | 0 | 1 |
| x509 | 0 | 1 |
