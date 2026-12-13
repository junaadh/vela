# Node's test suite under Vela

Node 26.12.1's test/parallel and test/sequential, run by
`crates/vela/tests/node_suite.rs` (see there for how). Written by its report mode.

| | tests |
|---|---|
| total | 5179 |
| pass | 644 |
| skip | 1083 |
| fail | 3452 |

## Commonest failures

| tests | reason | e.g. |
|---|---|---|
| 1661 | error[Error]: '' cannot be required: it is not a JavaScript module | test-assert-partial-deep-equal.js |
| 323 | needs node flags: --expose-internals | test-assert-myers-diff.js |
| 142 | needs node flags: --experimental-quic --no-warnings | test-quic-address-validation.mjs |
| 126 | error[Error]: Cannot find module: a built-in module Vela has not ported yet | test-blob-file-backed.js |
| 118 | needs node flags: --experimental-quic --experimental-stream-iter --no-warnings | test-quic-callback-error-onstream-async.mjs |
| 109 | needs node flags: --experimental-vfs | test-vfs-access-modes.js |
| 103 | error[Error]: No such built-in module: node:test | test-abortsignal-cloneable.js |
| 57 | error[TypeError]: undefined is not a function | test-benchmark-compare.js |
| 52 | needs node flags: --expose-gc | test-abort-controller-any-timeout.js |
| 51 | needs node flags: --experimental-stream-iter | test-fs-promises-file-handle-pull.js |
| 48 | error: No such built-in module: node:test [ERR_UNKNOWN_BUILTIN_MODULE] | test-abortsignal-any.mjs |
| 45 | error[AssertionError]: Expected values to be strictly deep-equal: | test-buffer-tostring-rangeerror.js |
| 45 | error[TypeError]: an object has no method '' | test-domain-load-after-set-uncaught-exception-capture.js |
| 44 | needs node flags: --experimental-dtls --no-warnings | test-dtls-alpn-validation.mjs |
| 31 | error[Error]: Cannot find module '' | test-benchmark-cli.js |
| 23 | needs node flags: --expose-internals --no-warnings | test-accessor-properties.js |
| 22 | needs node flags: --experimental-bench --no-warnings | test-bench-auto-run.js |
| 22 | needs node flags: --experimental-vm-modules | test-util-inspect-namespace.js |
| 20 | needs node flags: --no-warnings | test-blob-createobjecturl.js |
| 16 | needs node flags: --permission --allow-fs-read=* | test-permission-child-process-cli.js |
| 14 | needs node flags: --no-warnings --expose-internals | test-blob.js |
| 12 | error: host imports require named functions | test-child-process-prototype-tampering.mjs |
| 12 | error[TypeError]: cannot read properties of undefined (reading '') | test-bootstrap-modules.js |
| 12 | needs node flags: --experimental-vfs --expose-internals | test-vfs-invalid-package-json.js |
| 12 | needs node flags: --expose-internals --no-warnings --allow-natives-syntax | test-buffer-isutf8-isascii-fast.js |
| 11 | error[AssertionError]: Expected values to be strictly equal: | test-error-prepare-stack-trace.js |
| 10 | needs node flags: --permission --allow-fs-read=* --allow-child-process | test-permission-drop-diagnostics-channel.js |
| 8 | needs node flags: --experimental-dtls --no-warnings --expose-internals | test-dtls-accessors.mjs |
| 8 | needs node flags: --inspect=0 --experimental-network-inspection | test-inspector-network-arbitrary-data.js |
| 8 | needs node flags: --pending-deprecation | test-crypto-gcm-explicit-short-tag.js |
| 7 | error[Error]: node:child_process.spawn: unknown host export | test-child-process-spawn-args.mjs |
| 7 | error[ReferenceError]: ReadableStream is not defined | test-readable-from-web-enqueue-then-close.js |
| 7 | error[TypeError]: a function has no method '' | test-module-globalpaths-nodepath.js |
| 7 | needs node flags: --experimental-web-worker | test-webworker-blob-module-url.js |
| 6 | needs node flags: --experimental-shadow-realm | test-shadow-realm-allowed-builtin-modules.js |
| 5 | needs node flags: --abort-on-uncaught-exception | test-process-exception-capture-should-abort-on-uncaught.js |
| 5 | needs node flags: --allow-natives-syntax --expose-internals --no-warnings | test-blocklist-fast-api.js |
| 5 | needs node flags: --expose_gc | test-abortsignal-drop-settled-signals.mjs |
| 5 | needs node flags: --no-use-system-ca | test-tls-get-ca-certificates-worker-no-use-system-ca.js |
| 5 | needs node flags: --permission --allow-fs-read=* --allow-fs-write=* --allow-child-process | test-permission-fs-read-entrypoint.js |
| 4 | error[Error]: ENOENT: no such file or directory, open '' | test-cli-node-cli-manpage-env-vars.mjs |
| 4 | error[ReferenceError]: TextDecoder is not defined | test-filehandle-readablestream.js |
| 4 | needs node flags: --experimental-vm-modules --js-source-phase-imports | test-vm-module-linkmodulerequests-circular.js |
| 4 | needs node flags: --expose-internals --experimental-quic --no-warnings | test-quic-endpoint-state-transitions.mjs |
| 4 | needs node flags: --permission --allow-fs-read=* --allow-fs-write=* | test-permission-drop-fs-all.js |
| 4 | needs node flags: --unhandled-rejections=none | test-promise-unhandled-silent-no-hook.js |
| 3 | error[AssertionError]: The expression evaluated to a falsy value: | test-bad-unicode.js |
| 3 | error[Error]: node:net.createServer: unknown host export | test-fs-cp-async-socket.mjs |
| 3 | error[ReferenceError]: MessageChannel is not defined | test-messagechannel.js |
| 3 | error[ReferenceError]: SharedArrayBuffer is not defined | test-buffer-copy.js |
| 3 | error[ReferenceError]: structuredClone is not defined | test-common-must-not-mutate-object-deep.mjs |
| 3 | needs node flags: --enable-source-maps | test-runner-source-maps-invalid-json.js |
| 3 | needs node flags: --experimental-quic | test-quic-datagram-drop-oldest.mjs |
| 3 | needs node flags: --experimental-stream-iter --expose-gc | test-stream-iter-broadcast-waiter-cleanup.js |
| 3 | needs node flags: --expose-gc --expose-internals | test-fs-existssync-memleak-longpath.js |
| 3 | needs node flags: --expose-internals --expose-gc | test-internal-util-weakreference.js |
| 3 | needs node flags: --inspect=0 | test-inspector-already-activated-cli.js |
| 3 | needs node flags: --permission --allow-addons --allow-fs-read=* | test-permission-allow-addons-cli.js |
| 3 | needs node flags: --permission --allow-net --allow-fs-read=* | test-permission-drop-net.js |
| 3 | needs node flags: --unhandled-rejections=warn | test-promise-unhandled-warn-no-hook.js |

## By module

| module | pass | of |
|---|---|---|
| http | 0 | 429 |
| fs | 169 | 389 |
| http2 | 0 | 290 |
| quic | 0 | 268 |
| tls | 0 | 240 |
| stream | 151 | 232 |
| net | 0 | 174 |
| crypto | 0 | 169 |
| worker | 0 | 152 |
| vfs | 0 | 123 |
| child | 0 | 121 |
| repl | 0 | 109 |
| process | 13 | 104 |
| vm | 0 | 104 |
| zlib | 0 | 90 |
| cluster | 0 | 88 |
| runner | 0 | 85 |
| webcrypto | 0 | 85 |
| debugger | 0 | 83 |
| dgram | 0 | 83 |
| permission | 1 | 80 |
| inspector | 0 | 79 |
| buffer | 45 | 75 |
| diagnostics | 25 | 72 |
| whatwg | 27 | 72 |
| https | 0 | 70 |
| timers | 37 | 61 |
| async | 0 | 56 |
| dtls | 0 | 53 |
| domain | 0 | 50 |
| module | 2 | 38 |
| util | 6 | 37 |
| perf | 0 | 34 |
| dns | 0 | 32 |
| eslint | 0 | 31 |
| internal | 0 | 30 |
| snapshot | 0 | 29 |
| stream2 | 27 | 29 |
| bench | 0 | 28 |
| event | 24 | 28 |
| require | 2 | 25 |
| v8 | 0 | 24 |
| cli | 0 | 23 |
| compile | 0 | 23 |
| sqlite | 0 | 23 |
| console | 17 | 22 |
| readline | 11 | 22 |
| promise | 2 | 20 |
| trace | 0 | 18 |
| fastutf8stream | 0 | 17 |
| path | 12 | 17 |
| performance | 0 | 15 |
| url | 6 | 15 |
| assert | 1 | 14 |
| webstreams | 0 | 14 |
| common | 0 | 13 |
| heap | 0 | 12 |
| watch | 0 | 12 |
| cpu | 0 | 11 |
| pipe | 1 | 11 |
| stdin | 1 | 11 |
| next | 8 | 10 |
| shadow | 0 | 10 |
| errors | 0 | 9 |
| events | 4 | 9 |
| global | 2 | 9 |
| file | 6 | 8 |
| os | 3 | 8 |
| stdout | 2 | 7 |
| webworker | 0 | 7 |
| error | 0 | 6 |
| gc | 0 | 6 |
| node | 0 | 6 |
| eventtarget | 2 | 5 |
| heapdump | 0 | 5 |
| icu | 0 | 5 |
| listen | 0 | 5 |
| readable | 4 | 5 |
| signal | 1 | 5 |
| socket | 0 | 5 |
| stdio | 0 | 5 |
| webstream | 0 | 5 |
| abortsignal | 0 | 4 |
| blob | 0 | 4 |
| cwd | 0 | 4 |
| diagnostic | 0 | 4 |
| inspect | 0 | 4 |
| preload | 0 | 4 |
| promises | 0 | 4 |
| querystring | 3 | 4 |
| source | 0 | 4 |
| stream3 | 4 | 4 |
| string | 4 | 4 |
| uv | 0 | 4 |
| wrap | 0 | 4 |
| benchmark | 0 | 3 |
| blocklist | 0 | 3 |
| debug | 0 | 3 |
| disable | 0 | 3 |
| dotenv | 0 | 3 |
| eval | 0 | 3 |
| filehandle | 1 | 3 |
| microtask | 3 | 3 |
| parse | 0 | 3 |
| performanceobserver | 0 | 3 |
| primordials | 0 | 3 |
| set | 0 | 3 |
| startup | 0 | 3 |
| tcp | 0 | 3 |
| tty | 0 | 3 |
| urlpattern | 0 | 3 |
| warn | 0 | 3 |
| web | 0 | 3 |
| abortcontroller | 0 | 2 |
| als | 0 | 2 |
| config | 0 | 2 |
| dlopen | 0 | 2 |
| domexception | 1 | 2 |
| double | 0 | 2 |
| env | 0 | 2 |
| esm | 0 | 2 |
| eventsource | 1 | 2 |
| exception | 2 | 2 |
| fetch | 0 | 2 |
| force | 0 | 2 |
| handle | 1 | 2 |
| heapsnapshot | 0 | 2 |
| intl | 0 | 2 |
| memory | 0 | 2 |
| messaging | 0 | 2 |
| mime | 0 | 2 |
| no | 0 | 2 |
| npm | 0 | 2 |
| openssl | 0 | 2 |
| outgoing | 0 | 2 |
| queue | 0 | 2 |
| release | 0 | 2 |
| sea | 0 | 2 |
| structuredClone | 0 | 2 |
| sync | 1 | 2 |
| temporal | 0 | 2 |
| throw | 0 | 2 |
| tick | 0 | 2 |
| ttywrap | 1 | 2 |
| uncaught | 0 | 2 |
| unhandled | 0 | 2 |
| websocket | 0 | 2 |
| webstorage | 1 | 2 |
| windows | 0 | 2 |
| abort | 0 | 1 |
| aborted | 0 | 1 |
| accessor | 0 | 1 |
| arm | 0 | 1 |
| asyncresource | 0 | 1 |
| atomics | 0 | 1 |
| bad | 0 | 1 |
| bash | 0 | 1 |
| beforeexit | 1 | 1 |
| binding | 0 | 1 |
| bootstrap | 0 | 1 |
| broadcastchannel | 0 | 1 |
| btoa | 1 | 1 |
| c | 0 | 1 |
| client | 0 | 1 |
| code | 0 | 1 |
| compression | 0 | 1 |
| constants | 0 | 1 |
| corepack | 0 | 1 |
| coverage | 0 | 1 |
| cppheap | 0 | 1 |
| data | 0 | 1 |
| datetime | 0 | 1 |
| delayed | 0 | 1 |
| deprecation | 0 | 1 |
| destroy | 0 | 1 |
| diff | 0 | 1 |
| directory | 0 | 1 |
| dsa | 0 | 1 |
| dummy | 0 | 1 |
| duplex | 1 | 1 |
| emit | 0 | 1 |
| err | 0 | 1 |
| eventemitter | 0 | 1 |
| experimental | 0 | 1 |
| external | 0 | 1 |
| ffi | 0 | 1 |
| fileurltopathbuffer | 0 | 1 |
| finalization | 0 | 1 |
| find | 0 | 1 |
| fixed | 0 | 1 |
| freelist | 0 | 1 |
| freeze | 0 | 1 |
| get | 0 | 1 |
| h2 | 0 | 1 |
| h2leak | 0 | 1 |
| hash | 0 | 1 |
| init | 0 | 1 |
| instanceof | 1 | 1 |
| is | 0 | 1 |
| js | 0 | 1 |
| kill | 0 | 1 |
| macos | 0 | 1 |
| mark | 1 | 1 |
| math | 0 | 1 |
| max | 0 | 1 |
| messagechannel | 0 | 1 |
| messageevent | 0 | 1 |
| messageport | 0 | 1 |
| mock | 0 | 1 |
| navigator | 0 | 1 |
| nodeeventtarget | 0 | 1 |
| options | 0 | 1 |
| package | 0 | 1 |
| pending | 0 | 1 |
| primitive | 0 | 1 |
| priority | 0 | 1 |
| punycode | 0 | 1 |
| quotaexceedederror | 0 | 1 |
| ref | 0 | 1 |
| regression | 1 | 1 |
| resolution | 0 | 1 |
| resource | 0 | 1 |
| safe | 0 | 1 |
| security | 0 | 1 |
| setproctitle | 0 | 1 |
| sigint | 0 | 1 |
| socketaddress | 0 | 1 |
| spawn | 0 | 1 |
| stack | 0 | 1 |
| strace | 0 | 1 |
| streams | 1 | 1 |
| stringbytes | 1 | 1 |
| sys | 0 | 1 |
| testpy | 0 | 1 |
| tojson | 0 | 1 |
| tracing | 0 | 1 |
| tz | 0 | 1 |
| unicode | 0 | 1 |
| utf8 | 1 | 1 |
| validators | 0 | 1 |
| wasm | 0 | 1 |
| weakref | 0 | 1 |
| webapi | 0 | 1 |
| without | 0 | 1 |
| write | 0 | 1 |
| x509 | 0 | 1 |
