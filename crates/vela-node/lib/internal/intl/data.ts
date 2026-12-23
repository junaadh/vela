// en-US NumberFormat locale data, taken from Node 26's intl-number-edges output.
// Other locales have no data here: formatting always uses these patterns.

export interface CurrencyData {
  digits: number;
  symbol: string;
  narrow: string;
  one: string;
  other: string;
}

export interface UnitData {
  short: string;
  /** The short form for any count but one, where it differs: "2 days", "2 mths". */
  shortOther: string;
  longOne: string;
  longOther: string;
  narrow: string;
  spacedShort: boolean;
  spacedNarrow: boolean;
}

const NBSP = '\u00a0';

function currency(
  digits: number,
  symbol: string,
  narrow: string,
  one: string,
  other: string,
): CurrencyData {
  return { digits, symbol, narrow, one, other };
}

export const CURRENCIES: Record<string, CurrencyData> = {
  USD: currency(2, '$', '$', 'US dollar', 'US dollars'),
  EUR: currency(2, '€', '€', 'euro', 'euros'),
  GBP: currency(2, '£', '£', 'British pound', 'British pounds'),
  JPY: currency(0, '¥', '¥', 'Japanese yen', 'Japanese yen'),
  CNY: currency(2, 'CN¥', '¥', 'Chinese yuan', 'Chinese yuan'),
  INR: currency(2, '₹', '₹', 'Indian rupee', 'Indian rupees'),
  CAD: currency(2, 'CA$', '$', 'Canadian dollar', 'Canadian dollars'),
  AUD: currency(2, 'A$', '$', 'Australian dollar', 'Australian dollars'),
  CHF: currency(2, 'CHF' + NBSP, 'Fr.' + NBSP, 'Swiss franc', 'Swiss francs'),
  HKD: currency(2, 'HK$', '$', 'Hong Kong dollar', 'Hong Kong dollars'),
  NZD: currency(2, 'NZ$', '$', 'New Zealand dollar', 'New Zealand dollars'),
  SEK: currency(2, 'SEK' + NBSP, 'kr' + NBSP, 'Swedish krona', 'Swedish kronor'),
  KRW: currency(0, '₩', '₩', 'South Korean won', 'South Korean won'),
  SGD: currency(2, 'SGD' + NBSP, '$', 'Singapore dollar', 'Singapore dollars'),
  NOK: currency(2, 'NOK' + NBSP, 'kr' + NBSP, 'Norwegian krone', 'Norwegian kroner'),
  MXN: currency(2, 'MX$', '$', 'Mexican peso', 'Mexican pesos'),
  RUB: currency(2, 'RUB' + NBSP, '₽', 'Russian ruble', 'Russian rubles'),
  ZAR: currency(2, 'ZAR' + NBSP, 'R' + NBSP, 'South African rand', 'South African rand'),
  TRY: currency(2, 'TRY' + NBSP, '₺', 'Turkish Lira', 'Turkish Lira'),
  BRL: currency(2, 'R$', 'R$', 'Brazilian real', 'Brazilian reals'),
  TWD: currency(2, 'NT$', '$', 'New Taiwan dollar', 'New Taiwan dollars'),
  DKK: currency(2, 'DKK' + NBSP, 'kr' + NBSP, 'Danish krone', 'Danish kroner'),
  PLN: currency(2, 'PLN' + NBSP, 'zł' + NBSP, 'Polish zloty', 'Polish zlotys'),
  THB: currency(2, 'THB' + NBSP, '฿', 'Thai baht', 'Thai baht'),
  IDR: currency(0, 'IDR' + NBSP, 'Rp' + NBSP, 'Indonesian rupiah', 'Indonesian rupiahs'),
  HUF: currency(0, 'HUF' + NBSP, 'Ft' + NBSP, 'Hungarian forint', 'Hungarian forints'),
  CZK: currency(2, 'CZK' + NBSP, 'Kč' + NBSP, 'Czech koruna', 'Czech korunas'),
  ILS: currency(2, '₪', '₪', 'Israeli new shekel', 'Israeli new shekels'),
  CLP: currency(0, 'CLP' + NBSP, '$', 'Chilean peso', 'Chilean pesos'),
  PHP: currency(2, '₱', '₱', 'Philippine peso', 'Philippine pesos'),
  AED: currency(2, 'AED' + NBSP, 'AED' + NBSP, 'UAE dirham', 'UAE dirhams'),
  COP: currency(0, 'COP' + NBSP, '$', 'Colombian peso', 'Colombian pesos'),
  SAR: currency(2, 'SAR' + NBSP, 'SAR' + NBSP, 'Saudi riyal', 'Saudi riyals'),
  MYR: currency(2, 'MYR' + NBSP, 'RM' + NBSP, 'Malaysian ringgit', 'Malaysian ringgits'),
  RON: currency(2, 'RON' + NBSP, 'lei' + NBSP, 'Romanian leu', 'Romanian lei'),
  VND: currency(0, '₫', '₫', 'Vietnamese dong', 'Vietnamese dong'),
  ARS: currency(2, 'ARS' + NBSP, '$', 'Argentine peso', 'Argentine pesos'),
  KWD: currency(3, 'KWD' + NBSP, 'KWD' + NBSP, 'Kuwaiti dinar', 'Kuwaiti dinars'),
  BHD: currency(3, 'BHD' + NBSP, 'BHD' + NBSP, 'Bahraini dinar', 'Bahraini dinars'),
  JOD: currency(3, 'JOD' + NBSP, 'JOD' + NBSP, 'Jordanian dinar', 'Jordanian dinars'),
  ISK: currency(0, 'ISK' + NBSP, 'kr' + NBSP, 'Icelandic króna', 'Icelandic krónur'),
  MVR: currency(2, 'MVR' + NBSP, 'MVR' + NBSP, 'Maldivian rufiyaa', 'Maldivian rufiyaas'),
  NGN: currency(2, 'NGN' + NBSP, '₦', 'Nigerian naira', 'Nigerian nairas'),
  PKR: currency(2, 'PKR' + NBSP, 'Rs' + NBSP, 'Pakistani rupee', 'Pakistani rupees'),
  EGP: currency(2, 'EGP' + NBSP, 'E£', 'Egyptian pound', 'Egyptian pounds'),
  BDT: currency(2, 'BDT' + NBSP, '৳', 'Bangladeshi taka', 'Bangladeshi takas'),
  XAF: currency(0, 'FCFA' + NBSP, 'FCFA' + NBSP, 'Central African CFA franc', 'Central African CFA francs'),
  XCD: currency(2, 'EC$', '$', 'East Caribbean dollar', 'East Caribbean dollars'),
  XOF: currency(0, 'F\u202fCFA' + NBSP, 'F\u202fCFA' + NBSP, 'West African CFA franc', 'West African CFA francs'),
  XPF: currency(0, 'CFPF' + NBSP, 'CFPF' + NBSP, 'CFP franc', 'CFP francs'),
  XXX: currency(2, '¤', '¤', '(unknown currency)', '(unknown currency)'),
};

export function currencyData(code: string): CurrencyData {
  const known = CURRENCIES[code];
  if (known !== undefined) return known;
  return currency(2, code + NBSP, code + NBSP, code, code);
}

function unit(
  short: string,
  longOne: string,
  longOther: string,
  narrow: string,
  spacedShort: boolean,
  spacedNarrow: boolean,
  shortOther: string = short,
): UnitData {
  return { short, shortOther, longOne, longOther, narrow, spacedShort, spacedNarrow };
}

export const UNITS: Record<string, UnitData> = {
  acre: unit('ac', 'acre', 'acres', 'ac', true, false),
  bit: unit('bit', 'bit', 'bits', 'bit', true, false),
  byte: unit('byte', 'byte', 'bytes', 'B', true, false),
  celsius: unit('°C', 'degree Celsius', 'degrees Celsius', '°C', false, false),
  centimeter: unit('cm', 'centimeter', 'centimeters', 'cm', true, false),
  day: unit('day', 'day', 'days', 'd', true, false, 'days'),
  degree: unit('deg', 'degree', 'degrees', '°', true, false),
  fahrenheit: unit('°F', 'degree Fahrenheit', 'degrees Fahrenheit', '°', false, false),
  'fluid-ounce': unit('fl oz', 'fluid ounce', 'fluid ounces', 'fl oz', true, false),
  foot: unit('ft', 'foot', 'feet', '′', true, false),
  gallon: unit('gal', 'gallon', 'gallons', 'gal', true, false),
  gigabit: unit('Gb', 'gigabit', 'gigabits', 'Gb', true, false),
  gigabyte: unit('GB', 'gigabyte', 'gigabytes', 'GB', true, false),
  gram: unit('g', 'gram', 'grams', 'g', true, false),
  hectare: unit('ha', 'hectare', 'hectares', 'ha', true, false),
  hour: unit('hr', 'hour', 'hours', 'h', true, false),
  inch: unit('in', 'inch', 'inches', '″', true, false),
  kilobit: unit('kb', 'kilobit', 'kilobits', 'kb', true, false),
  kilobyte: unit('kB', 'kilobyte', 'kilobytes', 'kB', true, false),
  kilogram: unit('kg', 'kilogram', 'kilograms', 'kg', true, false),
  kilometer: unit('km', 'kilometer', 'kilometers', 'km', true, false),
  liter: unit('L', 'liter', 'liters', 'L', true, false),
  megabit: unit('Mb', 'megabit', 'megabits', 'Mb', true, false),
  megabyte: unit('MB', 'megabyte', 'megabytes', 'MB', true, false),
  meter: unit('m', 'meter', 'meters', 'm', true, false),
  microsecond: unit('μs', 'microsecond', 'microseconds', 'μs', true, false),
  mile: unit('mi', 'mile', 'miles', 'mi', true, false),
  'mile-scandinavian': unit('smi', 'mile-scandinavian', 'miles-scandinavian', 'smi', true, false),
  milliliter: unit('mL', 'milliliter', 'milliliters', 'mL', true, false),
  millimeter: unit('mm', 'millimeter', 'millimeters', 'mm', true, false),
  millisecond: unit('ms', 'millisecond', 'milliseconds', 'ms', true, false),
  minute: unit('min', 'minute', 'minutes', 'm', true, false),
  month: unit('mth', 'month', 'months', 'm', true, false, 'mths'),
  nanosecond: unit('ns', 'nanosecond', 'nanoseconds', 'ns', true, false),
  ounce: unit('oz', 'ounce', 'ounces', 'oz', true, false),
  percent: unit('%', 'percent', 'percent', '%', false, false),
  petabyte: unit('PB', 'petabyte', 'petabytes', 'PB', true, false),
  pound: unit('lb', 'pound', 'pounds', '#', true, false),
  second: unit('sec', 'second', 'seconds', 's', true, false),
  stone: unit('st', 'stone', 'stones', 'st', true, false),
  terabit: unit('Tb', 'terabit', 'terabits', 'Tb', true, false),
  terabyte: unit('TB', 'terabyte', 'terabytes', 'TB', true, false),
  week: unit('wk', 'week', 'weeks', 'w', true, false, 'wks'),
  yard: unit('yd', 'yard', 'yards', 'yd', true, false),
  year: unit('yr', 'year', 'years', 'y', true, false, 'yrs'),
  'kilometer-per-hour': unit('km/h', 'kilometer per hour', 'kilometers per hour', 'km/h', true, false),
  'mile-per-hour': unit('mph', 'mile per hour', 'miles per hour', 'mph', true, false),
  'megabyte-per-second': unit('MB/s', 'megabyte per second', 'megabytes per second', 'MB/s', true, false),
  'meter-per-second': unit('m/s', 'meter per second', 'meters per second', 'm/s', true, false),
  'liter-per-kilometer': unit('L/km', 'liter per kilometer', 'liters per kilometer', 'L/km', true, false),
  'mile-per-gallon': unit('mpg', 'mile per gallon', 'miles per gallon', 'mpg', true, false),
  'byte-per-day': unit('byte/d', 'byte per day', 'bytes per day', 'B/d', true, false),
  'foot-per-minute': unit('ft/min', 'foot per minute', 'feet per minute', '′/min', true, false),
};

export const COMPACT_SHORT = ['', 'K', 'M', 'B', 'T'];
export const COMPACT_LONG = ['', 'thousand', 'million', 'billion', 'trillion'];
