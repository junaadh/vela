// ICU's astronomical Hijri calendar ("islamic" and "islamic-rgsa"): a month begins the day
// after the new moon. Temporal has no such calendar. The moon is Duffett-Smith's, as ICU's.

const { MathAtan, MathAtan2, MathCos, MathFloor, MathPI, MathSin, MathSqrt, MathTan } = primordials;

const DAY_MS = 86400000;
/** 16 July 622, Julian. */
const HIJRA_MS = -42521587200000;
const CIVIL_EPOCH = 1948440;
const UNIX_EPOCH_JD = 2440588;
const SYNODIC_MONTH = 29.530588853;
const EPOCH_1990_JD = 2447891.5;
const TROPICAL_YEAR = 365.242191;
const RAD = MathPI / 180;
const SUN_LONGITUDE = 279.403303 * RAD;
const SUN_PERIGEE = 282.768422 * RAD;
const SUN_ECCENTRICITY = 0.016713;
const MOON_LONGITUDE = 318.351648 * RAD;
const MOON_PERIGEE = 36.34041 * RAD;
const MOON_NODE = 318.510107 * RAD;
const MOON_INCLINATION = 5.145396 * RAD;

function norm(angle: number): number {
  return angle - 2 * MathPI * MathFloor(angle / (2 * MathPI));
}

/** The angle from the sun to the moon at `ms`, in (-PI, PI]: negative before a new moon. */
function moonAge(ms: number): number {
  const day = ms / DAY_MS + 2440587.5 - EPOCH_1990_JD;
  const sunAnomaly = norm(norm(2 * MathPI / TROPICAL_YEAR * day) + SUN_LONGITUDE - SUN_PERIGEE);
  // Kepler's equation.
  let e = sunAnomaly;
  let delta = 0;
  do {
    delta = e - SUN_ECCENTRICITY * MathSin(e) - sunAnomaly;
    e -= delta / (1 - SUN_ECCENTRICITY * MathCos(e));
  } while (delta > 1e-5 || delta < -1e-5);
  const trueAnomaly = 2 * MathAtan(MathTan(e / 2) * MathSqrt((1 + SUN_ECCENTRICITY) / (1 - SUN_ECCENTRICITY)));
  const sun = norm(trueAnomaly + SUN_PERIGEE);

  const mean = norm(13.1763966 * RAD * day + MOON_LONGITUDE);
  let anomaly = norm(mean - 0.1114041 * RAD * day - MOON_PERIGEE);
  const evection = 1.2739 * RAD * MathSin(2 * (mean - sun) - anomaly);
  const annual = 0.1858 * RAD * MathSin(sunAnomaly);
  anomaly += evection - annual - 0.37 * RAD * MathSin(sunAnomaly);
  let moon = mean + evection + 6.2886 * RAD * MathSin(anomaly) - annual + 0.214 * RAD * MathSin(2 * anomaly);
  moon += 0.6583 * RAD * MathSin(2 * (moon - sun));
  const node = norm(MOON_NODE - 0.0529539 * RAD * day) - 0.16 * RAD * MathSin(sunAnomaly);
  const longitude = MathAtan2(MathSin(moon - node) * MathCos(MOON_INCLINATION), MathCos(moon - node)) + node;
  const age = norm(longitude - sun);
  return age > MathPI ? age - 2 * MathPI : age;
}

/** The first day, counted from the Hijra, of the month `month` months after it. */
function monthStart(month: number): number {
  let ms = HIJRA_MS + MathFloor(month * SYNODIC_MONTH) * DAY_MS;
  if (moonAge(ms) >= 0) {
    do ms -= DAY_MS; while (moonAge(ms) >= 0);
  } else {
    do ms += DAY_MS; while (moonAge(ms) < 0);
  }
  return MathFloor((ms - HIJRA_MS) / DAY_MS) + 1;
}

/** The year, month and day of the day `epochDay` days after 1 January 1970. */
export function islamicDate(epochDay: number): { year: number; month: number; day: number } {
  const days = epochDay + UNIX_EPOCH_JD - CIVIL_EPOCH;
  let month = MathFloor(days / SYNODIC_MONTH);
  if (days - MathFloor(month * SYNODIC_MONTH) >= 25 && moonAge(epochDay * DAY_MS) > 0) month++;
  let start = monthStart(month);
  while (start > days) start = monthStart(--month);
  const year = MathFloor(month / 12) + 1;
  return { year, month: month - (year - 1) * 12 + 1, day: days - start + 1 };
}
