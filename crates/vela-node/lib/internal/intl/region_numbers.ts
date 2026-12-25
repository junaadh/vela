// What the English regions change about en-US's numbers: spellings, symbols, separators and grouping.

import type { UnitData } from 'node:internal/intl/data';

const { ArrayPrototypeMap, ObjectCreate, StringFromCharCode } = primordials;

export type UnitChanges = Record<string, Partial<UnitData> | undefined>;
export type Names = Record<string, string[] | undefined>;
export type Symbols = Record<string, string | undefined>;

/** A compact name and the power of ten it stands for. */
export interface CompactStep { exp: number; label: string; /** Between a number and its long name. */ space: string }

export interface NumberRegion {
  units: UnitChanges;
  /** A currency's name for one and for more, where the region spells it differently. */
  names: Names;
  symbols: Symbols;
  narrows: Symbols;
  compactShort: CompactStep[];
  compactLong: CompactStep[];
  exponent: string;
  group: string;
  decimal: string;
  /** Groups of two digits above the thousands, as India writes. */
  lakh: boolean;
}

const NBSP = StringFromCharCode(160);
const NNBSP = StringFromCharCode(8239);
const ENGLISH_UNITS: UnitChanges = {
  centimeter: { longOne: 'centimetre', longOther: 'centimetres' },
  'fluid-ounce': { short: 'US fl oz', shortOther: 'US fl oz', longOne: 'US fluid ounce', longOther: 'US fluid ounces', narrow: 'US fl oz' },
  hour: { shortOther: 'hrs' },
  kilometer: { longOne: 'kilometre', longOther: 'kilometres' },
  meter: { longOne: 'metre', longOther: 'metres' },
  'mile-scandinavian': { longOne: 'Scandinavian mile', longOther: 'Scandinavian miles' },
  millimeter: { longOne: 'millimetre', longOther: 'millimetres' },
  pound: { narrow: 'lb' },
  second: { shortOther: 'secs' },
  stone: { longOther: 'stone' },
  'mile-per-gallon': { short: 'mpg US', shortOther: 'mpg US', longOne: 'mile per US gallon', longOther: 'miles per US gallon', narrow: 'mpgUS' },
};
const BRITISH_UNITS: UnitChanges = {
  ...ENGLISH_UNITS,
  fahrenheit: { narrow: '°F' },
  gallon: { short: 'US gal', shortOther: 'US gal', longOne: 'US gallon', longOther: 'US gallons', narrow: 'USgal' },
  liter: { short: 'l', shortOther: 'l', longOne: 'litre', longOther: 'litres', narrow: 'l' },
  milliliter: { short: 'ml', shortOther: 'ml', longOne: 'millilitre', longOther: 'millilitres', narrow: 'ml' },
  minute: { shortOther: 'mins' },
  percent: { longOne: 'per cent', longOther: 'per cent' },
  'meter-per-second': { longOne: 'metre per second', longOther: 'metres per second' },
  'liter-per-kilometer': { short: 'l/km', shortOther: 'l/km', longOne: 'litre per kilometre', longOther: 'litres per kilometre', narrow: 'l/km' },
};
const GB_UNITS: UnitChanges = { ...BRITISH_UNITS, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour' } };
const CA_UNITS: UnitChanges = { ...ENGLISH_UNITS, bit: { shortOther: 'bits', narrow: 'bits' }, byte: { shortOther: 'bytes' }, celsius: { narrow: '°', spacedShort: true }, fahrenheit: { narrow: '°F', spacedShort: true }, gallon: { short: 'US gal', shortOther: 'US gal', longOne: 'US gallon', longOther: 'US gallons', narrow: 'USgal' }, liter: { longOne: 'litre', longOther: 'litres' }, microsecond: { short: 'μsec', shortOther: 'μsecs' }, milliliter: { longOne: 'millilitre', longOther: 'millilitres' }, millisecond: { short: 'millisec', shortOther: 'millisecs' }, minute: { shortOther: 'mins', narrow: 'min' }, month: { short: 'mo', shortOther: 'mos' }, nanosecond: { short: 'nanosec', shortOther: 'nanosecs' }, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour' }, 'megabyte-per-second': { short: 'MB/sec', shortOther: 'MB/sec', narrow: 'MB/sec' }, 'meter-per-second': { longOne: 'metre per second', longOther: 'metres per second' }, 'liter-per-kilometer': { longOne: 'litre per kilometre', longOther: 'litres per kilometre' }, 'byte-per-day': { shortOther: 'bytes/d' } };
const AU_UNITS: UnitChanges = { ...ENGLISH_UNITS, fahrenheit: { narrow: '°F' }, gallon: { short: 'gal US', shortOther: 'gal US', longOne: 'US gallon', longOther: 'US gallons', narrow: 'gal US', spacedNarrow: true }, liter: { longOne: 'litre', longOther: 'litres' }, milliliter: { longOne: 'millilitre', longOther: 'millilitres' }, minute: { shortOther: 'mins' }, percent: { longOne: 'per cent', longOther: 'per cent' }, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour', spacedNarrow: true }, 'meter-per-second': { short: 'm/s.', shortOther: 'm/s.', longOne: 'metre per second', longOther: 'metres per second' }, 'liter-per-kilometer': { longOne: 'litre per kilometre', longOther: 'litres per kilometre' } };
const NZ_UNITS: UnitChanges = { ...BRITISH_UNITS, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour' } };
const IE_UNITS: UnitChanges = { ...BRITISH_UNITS, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour' } };
const IN_UNITS: UnitChanges = { ...BRITISH_UNITS, 'kilometer-per-hour': { short: 'kph', shortOther: 'kph', longOne: 'kilometre per hour', longOther: 'kilometres per hour', narrow: 'kph' } };
const ZA_UNITS: UnitChanges = { ...BRITISH_UNITS, 'kilometer-per-hour': { longOne: 'kilometre per hour', longOther: 'kilometres per hour' } };
const ENGLISH_NAMES: Names = ObjectCreate(null) as Names;
const BRITISH_NAMES: Names = {
  ...ENGLISH_NAMES,
  AFN: ['Afghan afghani', 'Afghan afghanis'],
  BDT: ['Bangladeshi taka', 'Bangladeshi taka'],
  BMD: ['Bermudian dollars', 'Bermudian dollars'],
  BYN: ['Belarusian roubles', 'Belarusian roubles'],
  ETB: ['Ethiopian birr', 'Ethiopian birr'],
  LSL: ['Lesotho maloti', 'Lesotho maloti'],
  MGA: ['Malagasy ariary', 'Malagasy ariary'],
  MVR: ['Maldivian rufiyaa', 'Maldivian rufiyaa'],
  RUB: ['Russian roubles', 'Russian roubles'],
  SHP: ['St Helena pounds', 'St Helena pounds'],
  SLL: ['Sierra Leonean leone (1964–2022)', 'Sierra Leonean leones (1964–2022)'],
  TRY: ['Turkish lira', 'Turkish lira'],
  VUV: ['Vanuatu vatu', 'Vanuatu vatu'],
};
const GB_NAMES: Names = { ...BRITISH_NAMES };
const CA_NAMES: Names = { ...ENGLISH_NAMES, AFN: ['Afghan afghani', 'Afghan afghanis'], BMD: ['Bermudian dollars', 'Bermudian dollars'], SHP: ['Saint Helena pounds', 'Saint Helena pounds'], STN: ['São Tomé and Príncipe dobras', 'São Tomé and Príncipe dobras'], TTD: ['Trinidad and Tobago dollars', 'Trinidad and Tobago dollars'] };
const AU_NAMES: Names = { ...ENGLISH_NAMES, BAM: ['Bosnia-Herzegovina convertible marka', 'Bosnia-Herzegovina convertible marka'], BBD: ['Barbados dollars', 'Barbados dollars'], BDT: ['Bangladeshi taka', 'Bangladeshi taka'], BMD: ['Bermuda dollars', 'Bermuda dollars'], BYN: ['Belarusian roubles', 'Belarusian roubles'], GEL: ['Georgian lari', 'Georgian lari'], ILS: ['Israeli sheckles', 'Israeli sheckles'], KZT: ['Kazakhstani tenge', 'Kazakhstani tenge'], LAK: ['Laotian kip', 'Laotian kip'], MGA: ['Malagasy ariary', 'Malagasy ariary'], MKD: ['Macedonian denar', 'Macedonian denar'], PGK: ['Papua New Guinean kinas', 'Papua New Guinean kinas'], QAR: ['Quatari riyals', 'Quatari riyals'], RUB: ['Russian roubles', 'Russian roubles'], SHP: ['St Helena pounds', 'St Helena pounds'], SLL: ['Sierra Leonean leone (1964–2022)', 'Sierra Leonean leones (1964–2022)'], SRD: ['Suriname dollars', 'Suriname dollars'], TRY: ['Turkish lire', 'Turkish lire'], UZS: ['Uzbekistani soms', 'Uzbekistani soms'], VND: ['Vietnamese dong', 'Vietnamese dongs'], WST: ['Samoan talas', 'Samoan talas'] };
const NZ_NAMES: Names = { ...BRITISH_NAMES };
const IE_NAMES: Names = { ...BRITISH_NAMES };
const IN_NAMES: Names = { ...BRITISH_NAMES, ANG: ['Netherlands Antillean Guilders', 'Netherlands Antillean Guilders'], KGS: ['Kyrgyzstani Soms', 'Kyrgyzstani Soms'], KZT: ['Kazakhstani Tenges', 'Kazakhstani Tenges'], SLE: ['Sierra Leonean Leones', 'Sierra Leonean Leones'], TJS: ['Tajikistani Somonis', 'Tajikistani Somonis'], TMT: ['Turkmenistani Manat', 'Turkmenistani Manat'], UZS: ['Uzbekistani Som', 'Uzbekistani Som'], VES: ['Venezuelan bolivars', 'Venezuelan bolivars'], XCG: ['Caribbean Guilders', 'Caribbean Guilders'], ZWG: ['Zimbabwean Gold', 'Zimbabwean Gold'] };
const ZA_NAMES: Names = { ...BRITISH_NAMES };
const ENGLISH_SYMBOLS: Symbols = ObjectCreate(null) as Symbols;
const BRITISH_SYMBOLS: Symbols = {
  ...ENGLISH_SYMBOLS,
  JPY: 'JP¥',
};
const GB_SYMBOLS: Symbols = { ...BRITISH_SYMBOLS, USD: 'US$' };
const CA_SYMBOLS: Symbols = { ...ENGLISH_SYMBOLS, CAD: '$', JPY: 'JP¥', USD: 'US$', XCG: 'Cg' + NBSP };
const AU_SYMBOLS: Symbols = { ...ENGLISH_SYMBOLS, AUD: '$', BRL: 'BRL' + NBSP, CAD: 'CAD' + NBSP, CNY: 'CNY' + NBSP, EUR: 'EUR' + NBSP, GBP: 'GBP' + NBSP, HKD: 'HKD' + NBSP, ILS: 'ILS' + NBSP, INR: 'INR' + NBSP, JPY: 'JPY' + NBSP, KRW: 'KRW' + NBSP, MXN: 'MXN' + NBSP, NZD: 'NZD' + NBSP, PHP: 'PHP' + NBSP, SCR: 'Rs' + NBSP, TWD: 'TWD' + NBSP, USD: 'USD' + NBSP, VND: 'VND' + NBSP, XAF: 'XAF' + NBSP, XCD: 'XCD' + NBSP, XOF: 'XOF' + NBSP, XPF: 'CFP' + NBSP };
const NZ_SYMBOLS: Symbols = { ...BRITISH_SYMBOLS, NZD: '$', USD: 'US$' };
const IE_SYMBOLS: Symbols = { ...BRITISH_SYMBOLS, USD: 'US$' };
const IN_SYMBOLS: Symbols = { ...BRITISH_SYMBOLS };
const ZA_SYMBOLS: Symbols = { ...BRITISH_SYMBOLS, USD: 'US$', ZAR: 'R' + NBSP };
const ENGLISH_NARROWS: Symbols = ObjectCreate(null) as Symbols;
const BRITISH_NARROWS: Symbols = { ...ENGLISH_NARROWS };
const GB_NARROWS: Symbols = { ...BRITISH_NARROWS };
const CA_NARROWS: Symbols = { ...ENGLISH_NARROWS, XCG: 'Cg' + NBSP };
const AU_NARROWS: Symbols = { ...ENGLISH_NARROWS, BDT: 'Tk' + NBSP, CUP: '₱', EGP: '£', ISK: 'Kr' + NBSP, PYG: 'Gs' + NBSP, SCR: 'Rs' + NBSP, SEK: 'Kr' + NBSP, UYU: '$U' + NBSP, XAF: 'XAF' + NBSP, XOF: 'XOF' + NBSP, XPF: 'CFP' + NBSP };
const NZ_NARROWS: Symbols = { ...BRITISH_NARROWS };
const IE_NARROWS: Symbols = { ...BRITISH_NARROWS };
const IN_NARROWS: Symbols = { ...BRITISH_NARROWS };
const ZA_NARROWS: Symbols = { ...BRITISH_NARROWS };

function steps(exps: number[], labels: string[], wide = 0): CompactStep[] {
  return ArrayPrototypeMap(exps, (exp: number, i: number) => ({ exp, label: labels[i], space: wide > 0 && i >= wide ? NNBSP : ' ' }));
}

const THOUSANDS = [3, 6, 9, 12];
export const COMPACT_SHORT = steps(THOUSANDS, ['K', 'M', 'B', 'T']);
export const COMPACT_LONG = steps(THOUSANDS, ['thousand', 'million', 'billion', 'trillion']);

function numbers(units: UnitChanges, names: Names, symbols: Symbols, narrows: Symbols, changes: Partial<NumberRegion> = {}): NumberRegion {
  return {
    units, names, symbols, narrows, compactShort: COMPACT_SHORT, compactLong: COMPACT_LONG,
    exponent: 'E', group: ',', decimal: '.', lakh: false, ...changes,
  };
}

export const GB_NUMBERS = numbers(GB_UNITS, GB_NAMES, GB_SYMBOLS, GB_NARROWS, { compactShort: steps(THOUSANDS, ['k', 'm', 'bn', 'tn']) });
export const CA_NUMBERS = numbers(CA_UNITS, CA_NAMES, CA_SYMBOLS, CA_NARROWS);
export const AU_NUMBERS = numbers(AU_UNITS, AU_NAMES, AU_SYMBOLS, AU_NARROWS, { exponent: 'e' });
export const NZ_NUMBERS = numbers(NZ_UNITS, NZ_NAMES, NZ_SYMBOLS, NZ_NARROWS);
export const IE_NUMBERS = numbers(IE_UNITS, IE_NAMES, IE_SYMBOLS, IE_NARROWS);
export const IN_NUMBERS = numbers(IN_UNITS, IN_NAMES, IN_SYMBOLS, IN_NARROWS, {
  compactShort: steps([3, 5, 7, 10, 12], ['K', 'L', 'Cr', 'KCr', 'LCr']),
  compactLong: steps([3, 5, 7, 12], ['thousand', 'lakh', 'crore', 'lakh' + NNBSP + 'crore'], 1),
  lakh: true,
});
export const ZA_NUMBERS = numbers(ZA_UNITS, ZA_NAMES, ZA_SYMBOLS, ZA_NARROWS, { group: NBSP, decimal: ',' });
