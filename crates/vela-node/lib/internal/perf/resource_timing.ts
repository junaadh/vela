// Ported from Node.js v26.12.1, lib/internal/perf/resource_timing.js (MIT: see crates/vela-node/LICENSE).
// The code is Node's; Vela's changes are types, ES module imports and exports in place of
// `require` and `module.exports`, and what a `Vela:` comment says.

// https://developer.mozilla.org/en-US/docs/Web/API/PerformanceResourceTiming

import { codes } from 'node:internal/errors';
import { PerformanceEntry, kSkipThrow } from 'node:internal/perf/performance_entry';
import assert from 'node:internal/assert';
import { enqueue, bufferResourceTiming } from 'node:internal/perf/observe';
import { validateThisInternalField } from 'node:internal/validators';
import { kEnumerableProperty } from 'node:internal/util';

const {
  ObjectDefineProperties,
  Symbol,
  SymbolToStringTag,
} = primordials;

const { ERR_ILLEGAL_CONSTRUCTOR } = codes;

/** https://fetch.spec.whatwg.org/#connection-timing-info */
interface ConnectionTimingInfo {
  domainLookupStartTime: number;
  domainLookupEndTime: number;
  connectionStartTime: number;
  connectionEndTime: number;
  secureConnectionStartTime: number;
  ALPNNegotiatedProtocol?: string;
}

/** https://fetch.spec.whatwg.org/#fetch-timing-info */
interface FetchTimingInfo {
  startTime: number;
  redirectStartTime: number;
  redirectEndTime: number;
  postRedirectStartTime: number;
  finalServiceWorkerStartTime: number;
  finalNetworkRequestStartTime: number;
  finalNetworkResponseStartTime: number;
  firstInterimNetworkResponseStartTime?: number;
  endTime: number;
  encodedBodySize: number;
  decodedBodySize: number;
  finalConnectionTimingInfo?: ConnectionTimingInfo | null;
  renderBlocking?: boolean;
}

/** https://fetch.spec.whatwg.org/#response-body-info */
interface ResponseBodyInfo {
  contentType?: string;
  contentEncoding?: string;
}

const kBodyInfo: unique symbol = Symbol('kBodyInfo') as typeof kBodyInfo;
const kCacheMode: unique symbol = Symbol('kCacheMode') as typeof kCacheMode;
const kRequestedUrl: unique symbol = Symbol('kRequestedUrl') as typeof kRequestedUrl;
const kTimingInfo: unique symbol = Symbol('kTimingInfo') as typeof kTimingInfo;
const kInitiatorType: unique symbol = Symbol('kInitiatorType') as typeof kInitiatorType;
const kDeliveryType: unique symbol = Symbol('kDeliveryType') as typeof kDeliveryType;
const kResponseStatus: unique symbol = Symbol('kResponseStatus') as typeof kResponseStatus;

class PerformanceResourceTiming extends PerformanceEntry {
  declare [kBodyInfo]?: ResponseBodyInfo;
  declare [kCacheMode]: string;
  declare [kRequestedUrl]: string;
  declare [kTimingInfo]: FetchTimingInfo;
  declare [kInitiatorType]: string;
  declare [kDeliveryType]: string;
  declare [kResponseStatus]: number;

  constructor(
    skipThrowSymbol: symbol | undefined = undefined,
    name: string | undefined = undefined,
    type: string | undefined = undefined,
  ) {
    if (skipThrowSymbol !== kSkipThrow) {
      throw new ERR_ILLEGAL_CONSTRUCTOR();
    }

    super(skipThrowSymbol, name, type);
  }

  override get name(): string {
    validateThisInternalField(this, kRequestedUrl, 'PerformanceResourceTiming');
    return this[kRequestedUrl];
  }

  override get startTime(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].startTime;
  }

  override get duration(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].endTime - this[kTimingInfo].startTime;
  }

  get initiatorType(): string {
    validateThisInternalField(this, kInitiatorType, 'PerformanceResourceTiming');
    return this[kInitiatorType];
  }

  get workerStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalServiceWorkerStartTime;
  }

  get redirectStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].redirectStartTime;
  }

  get redirectEnd(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].redirectEndTime;
  }

  get fetchStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].postRedirectStartTime;
  }

  get domainLookupStart(): number | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalConnectionTimingInfo?.domainLookupStartTime;
  }

  get domainLookupEnd(): number | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalConnectionTimingInfo?.domainLookupEndTime;
  }

  get connectStart(): number | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalConnectionTimingInfo?.connectionStartTime;
  }

  get connectEnd(): number | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalConnectionTimingInfo?.connectionEndTime;
  }

  get secureConnectionStart(): number | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo]
      .finalConnectionTimingInfo?.secureConnectionStartTime;
  }

  get nextHopProtocol(): string | undefined {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo]
      .finalConnectionTimingInfo?.ALPNNegotiatedProtocol;
  }

  get requestStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalNetworkRequestStartTime;
  }

  get finalResponseHeadersStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].finalNetworkResponseStartTime;
  }

  get firstInterimResponseStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].firstInterimNetworkResponseStartTime ?? 0;
  }

  get responseStart(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].firstInterimNetworkResponseStartTime ||
      this[kTimingInfo].finalNetworkResponseStartTime;
  }

  get responseEnd(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].endTime;
  }

  get encodedBodySize(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].encodedBodySize;
  }

  get decodedBodySize(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].decodedBodySize;
  }

  get transferSize(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    if (this[kCacheMode] === 'local') return 0;
    if (this[kCacheMode] === 'validated') return 300;

    return this[kTimingInfo].encodedBodySize + 300;
  }

  get deliveryType(): string {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kDeliveryType];
  }

  get responseStatus(): number {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kResponseStatus];
  }

  get renderBlockingStatus(): string {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kTimingInfo].renderBlocking === true ?
      'blocking' : 'non-blocking';
  }

  get contentType(): string {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kBodyInfo]?.contentType ?? '';
  }

  get contentEncoding(): string {
    validateThisInternalField(this, kTimingInfo, 'PerformanceResourceTiming');
    return this[kBodyInfo]?.contentEncoding ?? '';
  }

  override toJSON(): object {
    validateThisInternalField(this, kInitiatorType, 'PerformanceResourceTiming');
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      initiatorType: this[kInitiatorType],
      nextHopProtocol: this.nextHopProtocol,
      workerStart: this.workerStart,
      redirectStart: this.redirectStart,
      redirectEnd: this.redirectEnd,
      fetchStart: this.fetchStart,
      domainLookupStart: this.domainLookupStart,
      domainLookupEnd: this.domainLookupEnd,
      connectStart: this.connectStart,
      connectEnd: this.connectEnd,
      secureConnectionStart: this.secureConnectionStart,
      requestStart: this.requestStart,
      finalResponseHeadersStart: this.finalResponseHeadersStart,
      firstInterimResponseStart: this.firstInterimResponseStart,
      responseStart: this.responseStart,
      responseEnd: this.responseEnd,
      transferSize: this.transferSize,
      encodedBodySize: this.encodedBodySize,
      decodedBodySize: this.decodedBodySize,
      deliveryType: this.deliveryType,
      responseStatus: this.responseStatus,
      renderBlockingStatus: this.renderBlockingStatus,
      contentType: this.contentType,
      contentEncoding: this.contentEncoding,
    };
  }
}

ObjectDefineProperties(PerformanceResourceTiming.prototype, {
  initiatorType: kEnumerableProperty,
  nextHopProtocol: kEnumerableProperty,
  workerStart: kEnumerableProperty,
  redirectStart: kEnumerableProperty,
  redirectEnd: kEnumerableProperty,
  fetchStart: kEnumerableProperty,
  domainLookupStart: kEnumerableProperty,
  domainLookupEnd: kEnumerableProperty,
  connectStart: kEnumerableProperty,
  connectEnd: kEnumerableProperty,
  secureConnectionStart: kEnumerableProperty,
  requestStart: kEnumerableProperty,
  finalResponseHeadersStart: kEnumerableProperty,
  firstInterimResponseStart: kEnumerableProperty,
  responseStart: kEnumerableProperty,
  responseEnd: kEnumerableProperty,
  transferSize: kEnumerableProperty,
  encodedBodySize: kEnumerableProperty,
  decodedBodySize: kEnumerableProperty,
  deliveryType: kEnumerableProperty,
  responseStatus: kEnumerableProperty,
  renderBlockingStatus: kEnumerableProperty,
  contentType: kEnumerableProperty,
  contentEncoding: kEnumerableProperty,
  toJSON: kEnumerableProperty,
  [SymbolToStringTag]: {
    __proto__: null,
    configurable: true,
    value: 'PerformanceResourceTiming',
  },
});

function createPerformanceResourceTiming(
  requestedUrl: string,
  initiatorType: string,
  timingInfo: FetchTimingInfo,
  cacheMode: string = '',
  bodyInfo: ResponseBodyInfo | undefined,
  responseStatus: number,
  deliveryType: string,
): PerformanceResourceTiming {
  const resourceTiming = new PerformanceResourceTiming(kSkipThrow, requestedUrl, 'resource');

  resourceTiming[kInitiatorType] = initiatorType;
  resourceTiming[kRequestedUrl] = requestedUrl;
  // https://fetch.spec.whatwg.org/#fetch-timing-info
  // This class is using timingInfo assuming it's already validated.
  // The spec doesn't say to validate it in the class construction.
  resourceTiming[kTimingInfo] = timingInfo;
  resourceTiming[kCacheMode] = cacheMode;
  resourceTiming[kBodyInfo] = bodyInfo;
  resourceTiming[kDeliveryType] = deliveryType;
  resourceTiming[kResponseStatus] = responseStatus;

  return resourceTiming;
}

// https://w3c.github.io/resource-timing/#dfn-mark-resource-timing
function markResourceTiming(
  timingInfo: FetchTimingInfo,
  requestedUrl: string,
  initiatorType: string,
  global: object,
  cacheMode: string,
  bodyInfo: ResponseBodyInfo | undefined,
  responseStatus: number,
  deliveryType: string = '',
): PerformanceResourceTiming {
  // https://w3c.github.io/resource-timing/#dfn-setup-the-resource-timing-entry
  assert(
    cacheMode === '' || cacheMode === 'local',
    'cache must be an empty string or \'local\'',
  );
  const resource = createPerformanceResourceTiming(
    requestedUrl,
    initiatorType,
    timingInfo,
    cacheMode,
    bodyInfo,
    responseStatus,
    deliveryType,
  );

  enqueue(resource);
  bufferResourceTiming(resource);
  return resource;
}

export {
  PerformanceResourceTiming,
  markResourceTiming,
};
export type { FetchTimingInfo };
