// The Intl object. Each service lives in internal/intl; this module only wires them up.

import { hideOwnFunctions } from 'node:internal/namespace';
import { canonicalizeLocaleList } from 'node:internal/intl/common';
import {
  createNumberFormat,
  installNumberFormatPrototype,
  localeFormat,
  setNumberFormatCtor,
  supportedLocalesOf,
} from 'node:internal/intl/number_format';
import {
  createDateTimeFormat,
  dateToLocale,
  installDateTimeFormatPrototype,
  setDateTimeFormatCtor,
  supportedDateLocalesOf,
} from 'node:internal/intl/date_time_format';
import {
  createCollator,
  installCollatorPrototype,
  supportedCollatorLocalesOf,
} from 'node:internal/intl/collator';
import {
  createPluralRules,
  installPluralRulesPrototype,
  supportedPluralLocalesOf,
} from 'node:internal/intl/plural_rules';
import {
  createRelativeTimeFormat,
  installRelativeTimeFormatPrototype,
  supportedRelativeLocalesOf,
} from 'node:internal/intl/relative_time_format';
import {
  createListFormat,
  installListFormatPrototype,
  supportedListLocalesOf,
} from 'node:internal/intl/list_format';
import { createLocale, installLocalePrototype } from 'node:internal/intl/locale';
import {
  createDisplayNames,
  installDisplayNamesPrototype,
  supportedDisplayLocalesOf,
} from 'node:internal/intl/display_names';
import {
  createSegmenter,
  installSegmenterPrototype,
  supportedSegmenterLocalesOf,
} from 'node:internal/intl/segmenter';
import {
  createDurationFormat,
  installDurationFormatPrototype,
  supportedDurationLocalesOf,
} from 'node:internal/intl/duration_format';
import { supportedValuesOf as supportedValuesOfImpl } from 'node:internal/intl/supported_values';

const { FunctionPrototypeCall, ObjectDefineProperty, SymbolToStringTag, TypeError } = primordials;

function NumberFormat(this: unknown, locales?: unknown, options?: unknown): object {
  const target = new.target === undefined ? NumberFormat : new.target;
  return createNumberFormat(target, locales, options);
}

function DateTimeFormat(this: unknown, locales?: unknown, options?: unknown): object {
  const target = new.target === undefined ? DateTimeFormat : new.target;
  return createDateTimeFormat(target, locales, options);
}

function Collator(this: unknown, locales?: unknown, options?: unknown): object {
  const target = new.target === undefined ? Collator : new.target;
  return createCollator(target, locales, options);
}

function PluralRules(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.PluralRules requires 'new'");
  return createPluralRules(new.target, locales, options);
}

function RelativeTimeFormat(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.RelativeTimeFormat requires 'new'");
  return createRelativeTimeFormat(new.target, locales, options);
}

function ListFormat(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.ListFormat requires 'new'");
  return createListFormat(new.target, locales, options);
}

function Locale(this: unknown, tag?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.Locale requires 'new'");
  return createLocale(new.target, tag, options);
}

function DisplayNames(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.DisplayNames requires 'new'");
  return createDisplayNames(new.target, locales, options);
}

function Segmenter(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.Segmenter requires 'new'");
  return createSegmenter(new.target, locales, options);
}

function DurationFormat(this: unknown, locales?: unknown, options?: unknown): object {
  if (new.target === undefined) throw new TypeError("Constructor Intl.DurationFormat requires 'new'");
  return createDurationFormat(new.target, locales, options);
}

function installSupported(ctor: Function, fn: (locales?: unknown, options?: unknown) => string[]): void {
  ObjectDefineProperty(ctor, 'supportedLocalesOf', {
    __proto__: null,
    value: fn,
    writable: true,
    enumerable: false,
    configurable: true,
  });
  ObjectDefineProperty(fn, 'length', { __proto__: null, value: 1 });
}

ObjectDefineProperty(NumberFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(NumberFormat, 'prototype', { __proto__: null, writable: false });
installNumberFormatPrototype(NumberFormat.prototype as object, NumberFormat);
setNumberFormatCtor(NumberFormat);

ObjectDefineProperty(DateTimeFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(DateTimeFormat, 'prototype', { __proto__: null, writable: false });
installDateTimeFormatPrototype(DateTimeFormat.prototype as object, DateTimeFormat);
setDateTimeFormatCtor(DateTimeFormat);

ObjectDefineProperty(Collator, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(Collator, 'prototype', { __proto__: null, writable: false });
installCollatorPrototype(Collator.prototype as object, Collator);

ObjectDefineProperty(PluralRules, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(PluralRules, 'prototype', { __proto__: null, writable: false });
installPluralRulesPrototype(PluralRules.prototype as object, PluralRules);

ObjectDefineProperty(RelativeTimeFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(RelativeTimeFormat, 'prototype', { __proto__: null, writable: false });
installRelativeTimeFormatPrototype(RelativeTimeFormat.prototype as object, RelativeTimeFormat);

ObjectDefineProperty(ListFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(ListFormat, 'prototype', { __proto__: null, writable: false });
installListFormatPrototype(ListFormat.prototype as object, ListFormat);

ObjectDefineProperty(Locale, 'length', { __proto__: null, value: 1 });
ObjectDefineProperty(Locale, 'prototype', { __proto__: null, writable: false });
installLocalePrototype(Locale.prototype as object, Locale);

ObjectDefineProperty(DisplayNames, 'length', { __proto__: null, value: 2 });
ObjectDefineProperty(DisplayNames, 'prototype', { __proto__: null, writable: false });
installDisplayNamesPrototype(DisplayNames.prototype as object, DisplayNames);

ObjectDefineProperty(Segmenter, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(Segmenter, 'prototype', { __proto__: null, writable: false });
installSegmenterPrototype(Segmenter.prototype as object, Segmenter);

ObjectDefineProperty(DurationFormat, 'length', { __proto__: null, value: 0 });
ObjectDefineProperty(DurationFormat, 'prototype', { __proto__: null, writable: false });
installDurationFormatPrototype(DurationFormat.prototype as object, DurationFormat);

const numberSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedLocalesOf(locales, options);
  },
};
installSupported(NumberFormat, numberSupported.supportedLocalesOf);

const dateSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedDateLocalesOf(locales, options);
  },
};
installSupported(DateTimeFormat, dateSupported.supportedLocalesOf);

const collatorSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedCollatorLocalesOf(locales, options);
  },
};
installSupported(Collator, collatorSupported.supportedLocalesOf);

const pluralSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedPluralLocalesOf(locales, options);
  },
};
installSupported(PluralRules, pluralSupported.supportedLocalesOf);

const relativeSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedRelativeLocalesOf(locales, options);
  },
};
installSupported(RelativeTimeFormat, relativeSupported.supportedLocalesOf);

const listSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedListLocalesOf(locales, options);
  },
};
installSupported(ListFormat, listSupported.supportedLocalesOf);

const displaySupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedDisplayLocalesOf(locales, options);
  },
};
installSupported(DisplayNames, displaySupported.supportedLocalesOf);

const segmenterSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedSegmenterLocalesOf(locales, options);
  },
};
installSupported(Segmenter, segmenterSupported.supportedLocalesOf);

const durationSupported = {
  supportedLocalesOf(locales?: unknown, options?: unknown): string[] {
    return supportedDurationLocalesOf(locales, options);
  },
};
installSupported(DurationFormat, durationSupported.supportedLocalesOf);

function getCanonicalLocales(locales?: unknown): string[] {
  return canonicalizeLocaleList(locales);
}

function supportedValuesOf(key?: unknown): string[] {
  return supportedValuesOfImpl(key);
}

ObjectDefineProperty(getCanonicalLocales, 'length', { __proto__: null, value: 1 });
ObjectDefineProperty(supportedValuesOf, 'length', { __proto__: null, value: 1 });

export const Intl: {
  getCanonicalLocales: typeof getCanonicalLocales;
  supportedValuesOf: typeof supportedValuesOf;
  DateTimeFormat: typeof DateTimeFormat;
  NumberFormat: typeof NumberFormat;
  Collator: typeof Collator;
  PluralRules: typeof PluralRules;
  RelativeTimeFormat: typeof RelativeTimeFormat;
  ListFormat: typeof ListFormat;
  Locale: typeof Locale;
  DisplayNames: typeof DisplayNames;
  Segmenter: typeof Segmenter;
  DurationFormat: typeof DurationFormat;
} = {
  getCanonicalLocales,
  supportedValuesOf,
  DateTimeFormat,
  NumberFormat,
  Collator,
  PluralRules,
  RelativeTimeFormat,
  ListFormat,
  Locale,
  DisplayNames,
  Segmenter,
  DurationFormat,
};

hideOwnFunctions(Intl);
ObjectDefineProperty(Intl, SymbolToStringTag, {
  __proto__: null,
  value: 'Intl',
  writable: false,
  enumerable: false,
  configurable: true,
});

export function numberToLocaleString(value: number, locales: unknown, options: unknown): string {
  return localeFormat(value, locales, options);
}

export function bigintToLocaleString(value: bigint, locales: unknown, options: unknown): string {
  return localeFormat(value, locales, options);
}

export { temporalToLocaleString } from 'node:internal/intl/date_time_format';

export function durationToLocaleString(value: object, locales: unknown, options: unknown): string {
  const { format } = DurationFormat.prototype as { format(this: object, duration: object): string };
  return FunctionPrototypeCall(format, createDurationFormat(DurationFormat, locales, options), value);
}

export function dateToLocaleString(
  kind: 'toLocaleString' | 'toLocaleDateString' | 'toLocaleTimeString',
  date: unknown,
  locales: unknown,
  options: unknown,
): string {
  return dateToLocale(kind, date, locales, options);
}
