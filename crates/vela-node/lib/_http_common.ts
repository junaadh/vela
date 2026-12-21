// Node's `_http_common`. The parser constructor comes from
// `internalBinding('http_parser')` at load time, so a test can replace it first.
import {
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
} from 'node:internal/http';

type ParserCtor = new () => {
  initialize(type: number, resource: object): void;
};

const binding = internalBinding('http_parser') as {
  methods: string[];
  HTTPParser: ParserCtor;
};
const methods = binding.methods;
const HTTPParser = binding.HTTPParser;

const parsers = {
  alloc(): InstanceType<ParserCtor> {
    const parser = new HTTPParser();
    return parser;
  },
  free(_parser: unknown): void {},
};

function freeParser(parser: unknown): void {
  parsers.free(parser);
}

const CRLF = '\r\n';
const mod = {
  CRLF,
  methods,
  HTTPParser,
  parsers,
  freeParser,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
};

export default mod;
export {
  mod as 'module.exports',
  CRLF,
  methods,
  HTTPParser,
  parsers,
  freeParser,
  _checkIsHttpToken,
  _checkInvalidHeaderChar,
};
