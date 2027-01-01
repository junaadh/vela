/* The functions of Math that V8 has from Sun's fdlibm, as crates/vela-vm/src/ieee754.rs has them, so that each
   bit is what Node gives. A part begins with its name; only those that a program uses are in its C.
   Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
   Developed at SunSoft, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this
   software is freely granted, provided that this notice is preserved. */
//: v_fma
/* a * b + c, rounded once where Node's own build does so: for ARM, and not for Intel. */
V_INLINE double v_fma(double a, double b, double c) {
#if defined(__aarch64__)
  return __builtin_fma(a, b, c);
#else
  return a * b + c;
#endif
}
//: v_bits
V_INLINE uint64_t v_bits(double value) { union { double number; uint64_t bits; } as = { value }; return as.bits; }
//: v_of_bits
V_INLINE double v_of_bits(uint64_t bits) { union { uint64_t bits; double number; } as = { bits }; return as.number; }
//: v_high
V_INLINE int32_t v_high(double value) { return (int32_t)(v_bits(value) >> 32); }
//: v_low
V_INLINE uint32_t v_low(double value) { return (uint32_t)v_bits(value); }
//: v_words
V_INLINE double v_words(uint32_t high, uint32_t low) { return v_of_bits((uint64_t)high << 32 | low); }
//: v_with_high
V_INLINE double v_with_high(double value, uint32_t high) { return v_words(high, v_low(value)); }
//: v_cut
/* Without its low half. */
V_INLINE double v_cut(double value) { return v_words((uint32_t)v_high(value), 0); }
//: v_some
V_INLINE uint32_t v_some(uint32_t low) { return (low | (0u - low)) >> 31; }
//: v_scaled
/* value * 2^by, for what the remainder below needs. */
V_INLINE double v_scaled(double value, int by) { return value * v_of_bits((uint64_t)(0x3ff + by) << 52); }
//: v_quarters_far
/* x less a whole number of quarter turns, for one so large that 2/pi is needed to many places. */
static int v_quarters_far(const double *x, double *y, int e0, int nx) {
  static const int32_t two_over_pi[66] = {
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7,
    0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C,
    0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11,
    0x8B5A0A, 0x6D1F6D, 0x367ECF, 0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7,
    0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3, 0x91615E,
    0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B
  };
  static const double pio2[5] = { 1.57079625129699707031e+00, 7.54978941586159635335e-08, 5.39030252995776476554e-15, 3.28200341580791294123e-22, 1.27065575308067607349e-29 };
  const double two24 = 16777216.0, twon24 = 5.96046447753906250000e-08;
  const int jk = 4, jx = nx - 1;
  int jv = (e0 - 3) / 24;
  if (jv < 0) jv = 0;
  int q0 = e0 - 24 * (jv + 1), n, ih, jz = jk;
  double f[20] = { 0 }, q[20] = { 0 }, fq[20] = { 0 }, z, fw;
  int32_t iq[20] = { 0 };
  for (int i = 0, j = jv - jx; i <= jx + jk; i++, j++) f[i] = j < 0 ? 0 : (double)two_over_pi[j];
  for (int i = 0; i <= jk; i++) {
    fw = 0;
    for (int j = 0; j <= jx; j++) fw = v_fma(x[j], f[jx + i - j], fw);
    q[i] = fw;
  }
  for (;;) {
    z = q[jz];
    for (int i = 0, j = jz; j > 0; i++, j--) {
      fw = (double)(int32_t)(twon24 * z);
      iq[i] = (int32_t)v_fma(-two24, fw, z);
      z = q[j - 1] + fw;
    }
    z = v_scaled(z, q0);
    z = v_fma(-8.0, v_floor(z * 0.125), z);
    n = (int)z;
    z -= (double)n;
    ih = 0;
    if (q0 > 0) {
      int i = iq[jz - 1] >> (24 - q0);
      n += i;
      iq[jz - 1] -= i << (24 - q0);
      ih = iq[jz - 1] >> (23 - q0);
    } else if (q0 == 0) ih = iq[jz - 1] >> 23;
    else if (z >= 0.5) ih = 2;
    if (ih > 0) {
      int carry = 0;
      n++;
      for (int i = 0; i < jz; i++) {
        int32_t digit = iq[i];
        if (carry) iq[i] = 0xFFFFFF - digit;
        else if (digit) { carry = 1; iq[i] = 0x1000000 - digit; }
      }
      if (q0 == 1) iq[jz - 1] &= 0x7FFFFF;
      else if (q0 == 2) iq[jz - 1] &= 0x3FFFFF;
      if (ih == 2) {
        z = 1 - z;
        if (carry) z -= v_scaled(1, q0);
      }
    }
    if (z == 0) {
      int32_t any = 0;
      for (int i = jz - 1; i >= jk; i--) any |= iq[i];
      if (!any) {
        int k = 1;
        while (jk >= k && iq[jk - k] == 0) k++;
        for (int i = jz + 1; i <= jz + k; i++) {
          f[jx + i] = (double)two_over_pi[jv + i];
          fw = 0;
          for (int j = 0; j <= jx; j++) fw = v_fma(x[j], f[jx + i - j], fw);
          q[i] = fw;
        }
        jz += k;
        continue;
      }
    }
    break;
  }
  if (z == 0) {
    do { jz--; q0 -= 24; } while (iq[jz] == 0);
  } else {
    z = v_scaled(z, -q0);
    if (z >= two24) {
      fw = (double)(int32_t)(twon24 * z);
      iq[jz] = (int32_t)v_fma(-two24, fw, z);
      jz++;
      q0 += 24;
      iq[jz] = (int32_t)fw;
    } else iq[jz] = (int32_t)z;
  }
  fw = v_scaled(1, q0);
  for (int i = jz; i >= 0; i--) { q[i] = fw * (double)iq[i]; fw *= twon24; }
  for (int i = jz; i >= 0; i--) {
    fw = 0;
    for (int k = 0; k <= jk && k <= jz - i; k++) fw = v_fma(pio2[k], q[i + k], fw);
    fq[jz - i] = fw;
  }
  fw = 0;
  for (int i = jz; i >= 0; i--) fw += fq[i];
  y[0] = ih ? -fw : fw;
  fw = fq[0] - fw;
  for (int i = 1; i <= jz; i++) fw += fq[i];
  y[1] = ih ? -fw : fw;
  return n & 7;
}
//: v_quarters
/* x less a whole number of quarter turns, in two parts, and which quarter it is. */
static int v_quarters(double x, double *y) {
  static const int32_t near[32] = {
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB
  };
  static const double ZERO = 0.00000000000000000000e+00, HALF = 5.00000000000000000000e-01,
    TWO24 = 1.67772160000000000000e+07, INVPIO2 = 6.36619772367581382433e-01,
    PIO2_1 = 1.57079632673412561417e+00, PIO2_1T = 6.07710050650619224932e-11,
    PIO2_2 = 6.07710050630396597660e-11, PIO2_2T = 2.02226624879595063154e-21,
    PIO2_3 = 2.02226624871116645580e-21, PIO2_3T = 8.47842766036889956997e-32;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  if (ix < 0x4002D97C) {
    double sign = hx > 0 ? 1 : -1, z = x - sign * PIO2_1, rest = sign * PIO2_1T;
    if (ix == 0x3FF921FB) { z -= sign * PIO2_2; rest = sign * PIO2_2T; }
    y[0] = z - rest;
    y[1] = (z - y[0]) - rest;
    return hx > 0 ? 1 : -1;
  }
  if (ix <= 0x413921FB) {
    double t = __builtin_fabs(x);
    int n = (int)v_fma(t, INVPIO2, HALF);
    double fn = n, r = v_fma(-fn, PIO2_1, t), w = fn * PIO2_1T;
    y[0] = r - w;
    if (n >= 32 || ix == near[n - 1]) {
      int j = ix >> 20;
      if (j - ((v_high(y[0]) >> 20) & 0x7FF) > 16) {
        t = r;
        w = fn * PIO2_2;
        r = t - w;
        w = v_fma(fn, PIO2_2T, -((t - r) - w));
        y[0] = r - w;
        if (j - ((v_high(y[0]) >> 20) & 0x7FF) > 49) {
          t = r;
          w = fn * PIO2_3;
          r = t - w;
          w = v_fma(fn, PIO2_3T, -((t - r) - w));
          y[0] = r - w;
        }
      }
    }
    y[1] = (r - y[0]) - w;
    if (hx >= 0) return n;
    y[0] = -y[0];
    y[1] = -y[1];
    return -n;
  }
  int e0 = (ix >> 20) - 1046, nx = 3;
  double z = v_words((uint32_t)ix - ((uint32_t)e0 << 20), v_low(x)), tx[3];
  for (int i = 0; i < 2; i++) { tx[i] = (double)(int32_t)z; z = (z - tx[i]) * TWO24; }
  tx[2] = z;
  while (tx[nx - 1] == ZERO) nx--;
  int n = v_quarters_far(tx, y, e0, nx);
  if (hx >= 0) return n;
  y[0] = -y[0];
  y[1] = -y[1];
  return -n;
}
//: v_cos_near
static double v_cos_near(double x, double y) {
  static const double ONE = 1.00000000000000000000e+00, C1 = 4.16666666666666019037e-02,
    C2 = -1.38888888888741095749e-03, C3 = 2.48015872894767294178e-05,
    C4 = -2.75573143513906633035e-07, C5 = 2.08757232129817482790e-09,
    C6 = -1.13596475577881948265e-11;
  int32_t ix = v_high(x) & 0x7FFFFFFF;
  if (ix < 0x3E400000) return ONE;
  double z = x * x, r = z * v_fma(z, v_fma(z, v_fma(z, v_fma(z, v_fma(z, C6, C5), C4), C3), C2), C1);
  if (ix < 0x3FD33333) return ONE - v_fma(0.5, z, -v_fma(z, r, -(x * y)));
  double qx = ix > 0x3FE90000 ? 0.28125 : v_words((uint32_t)(ix - 0x00200000), 0);
  double iz = v_fma(0.5, z, -qx), a = ONE - qx;
  return a - (iz - v_fma(z, r, -(x * y)));
}
//: v_sin_near
static double v_sin_near(double x, double y, int both) {
  static const double HALF = 5.00000000000000000000e-01, S1 = -1.66666666666666324348e-01,
    S2 = 8.33333333332248946124e-03, S3 = -1.98412698298579493134e-04,
    S4 = 2.75573137070700676789e-06, S5 = -2.50507602534068634195e-08,
    S6 = 1.58969099521155010221e-10;
  if ((v_high(x) & 0x7FFFFFFF) < 0x3E400000) return x;
  double z = x * x, v = z * x, r = v_fma(z, v_fma(z, v_fma(z, v_fma(z, S6, S5), S4), S3), S2);
  if (!both) return v_fma(v, v_fma(z, r, S1), x);
  return x - v_fma(-v, S1, v_fma(z, v_fma(HALF, y, -(v * r)), -y));
}
//: v_sin
static double v_sin(double x) {
  int32_t ix = v_high(x) & 0x7FFFFFFF;
  double y[2];
  if (ix <= 0x3FE921FB) return v_sin_near(x, 0, 0);
  if (ix >= 0x7FF00000) return v_nan;
  switch (v_quarters(x, y) & 3) {
    case 0: return v_sin_near(y[0], y[1], 1);
    case 1: return v_cos_near(y[0], y[1]);
    case 2: return -v_sin_near(y[0], y[1], 1);
    default: return -v_cos_near(y[0], y[1]);
  }
}
//: v_cos
static double v_cos(double x) {
  int32_t ix = v_high(x) & 0x7FFFFFFF;
  double y[2];
  if (ix <= 0x3FE921FB) return v_cos_near(x, 0);
  if (ix >= 0x7FF00000) return v_nan;
  switch (v_quarters(x, y) & 3) {
    case 0: return v_cos_near(y[0], y[1]);
    case 1: return -v_sin_near(y[0], y[1], 1);
    case 2: return -v_cos_near(y[0], y[1]);
    default: return v_sin_near(y[0], y[1], 1);
  }
}
//: v_tan_near
/* The tangent, or with odd -1 / it. */
static double v_tan_near(double x, double y, int odd) {
  static const double T[13] = { 3.33333333333334091986e-01, 1.33333333333201242699e-01, 5.39682539762260521377e-02, 2.18694882948595424599e-02, 8.86323982359930005737e-03, 3.59207910759131235356e-03, 1.45620945432529025516e-03, 5.88041240820264096874e-04, 2.46463134818469906812e-04, 7.81794442939557092300e-05, 7.14072491382608190305e-05, -1.85586374855275456654e-05, 2.59073051863633712884e-05 };
  static const double ONE = 1.00000000000000000000e+00, PIO4 = 7.85398163397448278999e-01,
    PIO4LO = 3.06161699786838301793e-17;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  if (ix < 0x3E300000) {
    if (!odd) return x;
    if (((uint32_t)ix | v_low(x)) == 0) return ONE / __builtin_fabs(x);
    double w = x + y, z = v_cut(w), v = y - (z - x), a = -ONE / w, t = v_cut(a), s = v_fma(t, z, ONE);
    return v_fma(a, v_fma(t, v, s), t);
  }
  if (ix >= 0x3FE59428) {
    if (hx < 0) { x = -x; y = -y; }
    x = (PIO4 - x) + (PIO4LO - y);
    y = 0;
  }
  double z = x * x, w = z * z;
  double r = v_fma(w, v_fma(w, v_fma(w, v_fma(w, v_fma(w, T[11], T[9]), T[7]), T[5]), T[3]), T[1]);
  double v = z * v_fma(w, v_fma(w, v_fma(w, v_fma(w, v_fma(w, T[12], T[10]), T[8]), T[6]), T[4]), T[2]);
  double s = z * x;
  r = v_fma(z, v_fma(s, r + v, y), y);
  r = v_fma(T[0], s, r);
  w = x + r;
  if (ix >= 0x3FE59428) {
    v = odd ? -1 : 1;
    return (double)(1 - ((hx >> 30) & 2)) * v_fma(-2.0, x - (w * w / (w + v) - r), v);
  }
  if (!odd) return w;
  z = v_cut(w);
  v = r - (z - x);
  double a = -1.0 / w, t = v_cut(a);
  return v_fma(a, v_fma(t, v, v_fma(t, z, 1.0)), t);
}
//: v_tan
static double v_tan(double x) {
  int32_t ix = v_high(x) & 0x7FFFFFFF;
  double y[2];
  if (ix <= 0x3FE921FB) return v_tan_near(x, 0, 0);
  if (ix >= 0x7FF00000) return v_nan;
  int n = v_quarters(x, y);
  return v_tan_near(y[0], y[1], n & 1);
}
//: v_arc
/* What the arc sine and the arc cosine share. */
V_INLINE double v_arc(double z) {
  static const double PS0 = 1.66666666666666657415e-01, PS1 = -3.25565818622400915405e-01,
    PS2 = 2.01212532134862925881e-01, PS3 = -4.00555345006794114027e-02,
    PS4 = 7.91534994289814532176e-04, PS5 = 3.47933107596021167570e-05,
    QS1 = -2.40339491173441421878e+00, QS2 = 2.02094576023350569471e+00,
    QS3 = -6.88283971605453293030e-01, QS4 = 7.70381505559019352791e-02;
  double p = z * v_fma(z, v_fma(z, v_fma(z, v_fma(z, v_fma(z, PS5, PS4), PS3), PS2), PS1), PS0);
  return p / v_fma(z, v_fma(z, v_fma(z, v_fma(z, QS4, QS3), QS2), QS1), 1.0);
}
//: v_acos
static double v_acos(double x) {
  static const double ONE = 1.00000000000000000000e+00, PI = 3.14159265358979311600e+00,
    PIO2_HI = 1.57079632679489655800e+00, PIO2_LO = 6.12323399573676603587e-17;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  if (ix >= 0x3FF00000) {
    if (((uint32_t)(ix - 0x3FF00000) | v_low(x)) == 0) return hx > 0 ? 0.0 : v_fma(2.0, PIO2_LO, PI);
    return v_nan;
  }
  if (ix < 0x3FE00000) {
    if (ix <= 0x3C600000) return PIO2_HI + PIO2_LO;
    return PIO2_HI - (x - v_fma(-x, v_arc(x * x), PIO2_LO));
  }
  if (hx < 0) {
    double z = (ONE + x) * 0.5, s = __builtin_sqrt(z);
    return v_fma(-2.0, s + v_fma(v_arc(z), s, -PIO2_LO), PI);
  }
  double z = (ONE - x) * 0.5, s = __builtin_sqrt(z), df = v_cut(s), c = v_fma(-df, df, z) / (s + df);
  return 2.0 * (df + v_fma(v_arc(z), s, c));
}
//: v_asin
static double v_asin(double x) {
  static const double ONE = 1.00000000000000000000e+00, PIO2_HI = 1.57079632679489655800e+00,
    PIO2_LO = 6.12323399573676603587e-17, PIO4_HI = 7.85398163397448278999e-01;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  if (ix >= 0x3FF00000) return ((uint32_t)(ix - 0x3FF00000) | v_low(x)) == 0 ? v_fma(x, PIO2_HI, x * PIO2_LO) : v_nan;
  if (ix < 0x3FE00000) return ix < 0x3E400000 ? x : v_fma(x, v_arc(x * x), x);
  double t = (ONE - __builtin_fabs(x)) * 0.5, r = v_arc(t), s = __builtin_sqrt(t), made;
  if (ix >= 0x3FEF3333) made = PIO2_HI - v_fma(2.0, v_fma(s, r, s), -PIO2_LO);
  else {
    double w = v_cut(s), c = v_fma(-w, w, t) / (s + w);
    double p = v_fma(2.0 * s, r, -v_fma(-2.0, c, PIO2_LO)), q = v_fma(-2.0, w, PIO4_HI);
    made = PIO4_HI - (p - q);
  }
  return hx > 0 ? made : -made;
}
//: v_atan
static double v_atan(double x) {
  static const double ATANHI[4] = { 4.63647609000806093515e-01, 7.85398163397448278999e-01, 9.82793723247329054082e-01, 1.57079632679489655800e+00 };
  static const double ATANLO[4] = { 2.26987774529616870924e-17, 3.06161699786838301793e-17, 1.39033110312309984516e-17, 6.12323399573676603587e-17 };
  static const double AT[11] = { 3.33333333333329318027e-01, -1.99999999998764832476e-01, 1.42857142725034663711e-01, -1.11111104054623557880e-01, 9.09088713343650656196e-02, -7.69187620504482999495e-02, 6.66107313738753120669e-02, -5.83357013379057348645e-02, 4.97687799461593236017e-02, -3.65315727442169155270e-02, 1.62858201153657823623e-02 };
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  int id = -1;
  if (ix >= 0x44100000) {
    if (x != x) return v_nan;
    return hx > 0 ? ATANHI[3] + ATANLO[3] : -ATANHI[3] - ATANLO[3];
  }
  if (ix < 0x3FDC0000) {
    if (ix < 0x3E400000) return x;
  } else {
    x = __builtin_fabs(x);
    if (ix < 0x3FE60000) { id = 0; x = v_fma(2.0, x, -1.0) / (2.0 + x); }
    else if (ix < 0x3FF30000) { id = 1; x = (x - 1.0) / (x + 1.0); }
    else if (ix < 0x40038000) { id = 2; x = (x - 1.5) / v_fma(1.5, x, 1.0); }
    else { id = 3; x = -1.0 / x; }
  }
  double z = x * x, w = z * z;
  double s1 = z * v_fma(w, v_fma(w, v_fma(w, v_fma(w, v_fma(w, AT[10], AT[8]), AT[6]), AT[4]), AT[2]), AT[0]);
  double s2 = w * v_fma(w, v_fma(w, v_fma(w, v_fma(w, AT[9], AT[7]), AT[5]), AT[3]), AT[1]);
  if (id < 0) return v_fma(-x, s1 + s2, x);
  z = ATANHI[id] - (v_fma(x, s1 + s2, -ATANLO[id]) - x);
  return hx < 0 ? -z : z;
}
//: v_atan2
static double v_atan2(double y, double x) {
  static const double TINY = 1.0e-300, PI_O_4 = 7.8539816339744827900E-01,
    PI_O_2 = 1.5707963267948965580E+00, PI = 3.1415926535897931160E+00,
    PI_LO = 1.2246467991473531772E-16;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF, hy = v_high(y), iy = hy & 0x7FFFFFFF;
  uint32_t lx = v_low(x), ly = v_low(y);
  if (x != x || y != y) return v_nan;
  if ((((uint32_t)hx - 0x3FF00000u) | lx) == 0) return v_atan(y);
  int m = ((hy >> 31) & 1) | ((hx >> 30) & 2);
  if (((uint32_t)iy | ly) == 0) return m < 2 ? y : m == 2 ? PI + TINY : -PI - TINY;
  if (((uint32_t)ix | lx) == 0) return hy < 0 ? -PI_O_2 - TINY : PI_O_2 + TINY;
  if (ix == 0x7FF00000) {
    if (iy == 0x7FF00000) {
      return m == 0 ? PI_O_4 + TINY : m == 1 ? -PI_O_4 - TINY : m == 2 ? v_fma(3.0, PI_O_4, TINY) : v_fma(-3.0, PI_O_4, -TINY);
    }
    return m == 0 ? 0.0 : m == 1 ? -0.0 : m == 2 ? PI + TINY : -PI - TINY;
  }
  if (iy == 0x7FF00000) return hy < 0 ? -PI_O_2 - TINY : PI_O_2 + TINY;
  int k = (iy - ix) >> 20;
  double z;
  if (k > 60) { m &= 1; z = v_fma(0.5, PI_LO, PI_O_2); }
  else if (hx < 0 && k < -60) z = 0;
  else z = v_atan(__builtin_fabs(y / x));
  return m == 0 ? z : m == 1 ? -z : m == 2 ? PI - (z - PI_LO) : (z - PI_LO) - PI;
}
//: v_exp
static double v_exp(double x) {
  static const double ONE = 1.0, O_THRESHOLD = 7.09782712893383973096e+02,
    U_THRESHOLD = -7.45133219101941108420e+02, INVLN2 = 1.44269504088896338700e+00,
    P1 = 1.66666666666666019037e-01, P2 = -2.77777777770155933842e-03,
    P3 = 6.61375632143793436117e-05, P4 = -1.65339022054652515390e-06,
    P5 = 4.13813679705723846039e-08, E = 2.718281828459045, TWOM1000 = 9.33263618503218878990e-302,
    TWO1023 = 8.988465674311579539e307;
  double hi = 0, lo = 0;
  int k = 0;
  uint32_t hx = (uint32_t)v_high(x);
  int less = (int)(hx >> 31);
  hx &= 0x7FFFFFFF;
  if (hx >= 0x40862E42) {
    if (x != x) return v_nan;
    if (x > O_THRESHOLD) return v_infinity;
    if (x < U_THRESHOLD) return 0;
  }
  if (hx > 0x3FD62E42) {
    if (hx < 0x3FF0A2B2) {
      if (x == 1.0) return E;
      hi = less ? x + 6.93147180369123816490e-01 : x - 6.93147180369123816490e-01;
      lo = less ? -1.90821492927058770002e-10 : 1.90821492927058770002e-10;
      k = less ? -1 : 1;
    } else {
      k = (int)v_fma(INVLN2, x, less ? -0.5 : 0.5);
      double t = k;
      hi = v_fma(-t, 6.93147180369123816490e-01, x);
      lo = t * 1.90821492927058770002e-10;
    }
    x = hi - lo;
  } else if (hx < 0x3E300000) return ONE + x;
  double t = x * x;
  double twopk = v_words(0x3FF00000u + ((uint32_t)(k >= -1021 ? k : k + 1000) << 20), 0);
  double c = v_fma(-t, v_fma(t, v_fma(t, v_fma(t, v_fma(t, P5, P4), P3), P2), P1), x);
  if (k == 0) return ONE - ((x * c) / (c - 2.0) - x);
  double y = ONE - ((lo - (x * c) / (2.0 - c)) - hi);
  if (k == 1024) return y * 2.0 * TWO1023;
  return k >= -1021 ? y * twopk : y * twopk * TWOM1000;
}
//: v_expm1
static double v_expm1(double x) {
  static const double ONE = 1.0, O_THRESHOLD = 7.09782712893383973096e+02,
    LN2_HI = 6.93147180369123816490e-01, LN2_LO = 1.90821492927058770002e-10,
    INVLN2 = 1.44269504088896338700e+00, Q1 = -3.33333333333331316428e-02,
    Q2 = 1.58730158725481460165e-03, Q3 = -7.93650757867487942473e-05,
    Q4 = 4.00821782732936239552e-06, Q5 = -2.01099218183624371326e-07;
  uint32_t hx = (uint32_t)v_high(x);
  int less = (int)(hx >> 31), k = 0;
  hx &= 0x7FFFFFFF;
  if (hx >= 0x4043687A) {
    if (x != x) return v_nan;
    if (x > O_THRESHOLD) return v_infinity;
    if (less) return -1.0;
  }
  double c = 0;
  if (hx > 0x3FD62E42) {
    double hi, lo;
    if (hx < 0x3FF0A2B2) {
      hi = less ? x + LN2_HI : x - LN2_HI;
      lo = less ? -LN2_LO : LN2_LO;
      k = less ? -1 : 1;
    } else {
      k = (int)v_fma(INVLN2, x, less ? -0.5 : 0.5);
      double t = k;
      hi = v_fma(-t, LN2_HI, x);
      lo = t * LN2_LO;
    }
    x = hi - lo;
    c = (hi - x) - lo;
  } else if (hx < 0x3C900000) return x;
  double hfx = 0.5 * x, hxs = x * hfx;
  double r1 = v_fma(hxs, v_fma(hxs, v_fma(hxs, v_fma(hxs, v_fma(hxs, Q5, Q4), Q3), Q2), Q1), ONE);
  double t = v_fma(-r1, hfx, 3.0), e = hxs * ((r1 - t) / v_fma(-x, t, 6.0));
  if (k == 0) return x - v_fma(x, e, -hxs);
  double twopk = v_words(0x3FF00000u + ((uint32_t)k << 20), 0);
  e = v_fma(x, e - c, -c);
  e -= hxs;
  if (k == -1) return v_fma(0.5, x - e, -0.5);
  if (k == 1) return x < -0.25 ? -2.0 * (e - (x + 0.5)) : v_fma(2.0, x - e, ONE);
  if (k <= -2 || k > 56) {
    double y = ONE - (e - x);
    y = k == 1024 ? y * 2.0 * 8.98846567431158e+307 : y * twopk;
    return y - ONE;
  }
  if (k < 20) {
    t = v_words((uint32_t)(0x3FF00000 - (0x200000 >> k)), 0);
    return (t - (e - x)) * twopk;
  }
  t = v_words((uint32_t)((0x3FF - k) << 20), 0);
  return (x - (e + t) + ONE) * twopk;
}
//: v_log
static double v_log(double x) {
  static const double LN2_HI = 6.93147180369123816490e-01, LN2_LO = 1.90821492927058770002e-10,
    TWO54 = 1.80143985094819840000e+16, LG1 = 6.666666666666735130e-01,
    LG2 = 3.999999999940941908e-01, LG3 = 2.857142874366239149e-01,
    LG4 = 2.222219843214978396e-01, LG5 = 1.818357216161805012e-01,
    LG6 = 1.531383769920937332e-01, LG7 = 1.479819860511658591e-01;
  int32_t hx = v_high(x);
  int k = 0;
  if (hx < 0x00100000) {
    if (((uint32_t)(hx & 0x7FFFFFFF) | v_low(x)) == 0) return -v_infinity;
    if (hx < 0) return v_nan;
    k -= 54;
    x *= TWO54;
    hx = v_high(x);
  }
  if (hx >= 0x7FF00000) return x + x;
  k += (hx >> 20) - 1023;
  hx &= 0x000FFFFF;
  int32_t i = (hx + 0x95F64) & 0x100000;
  x = v_with_high(x, (uint32_t)(hx | (i ^ 0x3FF00000)));
  k += i >> 20;
  double f = x - 1.0, dk = k;
  if ((0x000FFFFF & (2 + hx)) < 3) {
    if (f == 0) return k == 0 ? 0 : v_fma(dk, LN2_HI, dk * LN2_LO);
    double r = f * f * v_fma(-0.33333333333333333, f, 0.5);
    return k == 0 ? f - r : v_fma(dk, LN2_HI, -(v_fma(-dk, LN2_LO, r) - f));
  }
  double s = f / (2.0 + f), z = s * s, w = z * z;
  double t1 = w * v_fma(w, v_fma(w, LG6, LG4), LG2), t2 = z * v_fma(w, v_fma(w, v_fma(w, LG7, LG5), LG3), LG1);
  double r = t2 + t1;
  if (((hx - 0x6147A) | (0x6B851 - hx)) > 0) {
    double hfsq = 0.5 * f * f;
    return k == 0 ? f - v_fma(-s, hfsq + r, hfsq) : v_fma(dk, LN2_HI, -((hfsq - v_fma(s, hfsq + r, dk * LN2_LO)) - f));
  }
  return k == 0 ? v_fma(-s, f - r, f) : v_fma(dk, LN2_HI, -(v_fma(s, f - r, -(dk * LN2_LO)) - f));
}
//: v_log1p
static double v_log1p(double x) {
  static const double LN2_HI = 6.93147180369123816490e-01, LN2_LO = 1.90821492927058770002e-10,
    LP1 = 6.666666666666735130e-01, LP2 = 3.999999999940941908e-01,
    LP3 = 2.857142874366239149e-01, LP4 = 2.222219843214978396e-01,
    LP5 = 1.818357216161805012e-01, LP6 = 1.531383769920937332e-01,
    LP7 = 1.479819860511658591e-01;
  int32_t hx = v_high(x), ax = hx & 0x7FFFFFFF, hu = 0;
  int k = 1;
  double f = 0, c = 0;
  if (hx < 0x3FDA827A) {
    if (ax >= 0x3FF00000) return x == -1.0 ? -v_infinity : v_nan;
    if (ax < 0x3E200000) return ax < 0x3C900000 ? x : v_fma(-(x * x), 0.5, x);
    if (hx > 0 || hx <= (int32_t)0xBFD2BEC4u) { k = 0; f = x; hu = 1; }
  }
  if (hx >= 0x7FF00000) return x + x;
  if (k != 0) {
    double u = hx < 0x43400000 ? 1.0 + x : x;
    hu = v_high(u);
    k = (hu >> 20) - 1023;
    if (hx < 0x43400000) c = (k > 0 ? 1.0 - (u - x) : x - (u - 1.0)) / u;
    hu &= 0x000FFFFF;
    if (hu < 0x6A09E) u = v_with_high(u, (uint32_t)(hu | 0x3FF00000));
    else {
      k++;
      u = v_with_high(u, (uint32_t)(hu | 0x3FE00000));
      hu = (0x00100000 - hu) >> 2;
    }
    f = u - 1.0;
  }
  double hfsq = 0.5 * f * f, dk = k;
  if (hu == 0) {
    if (f == 0) return k == 0 ? 0 : v_fma(dk, LN2_HI, v_fma(dk, LN2_LO, c));
    double r = hfsq * v_fma(-0.66666666666666666, f, 1.0);
    return k == 0 ? f - r : v_fma(dk, LN2_HI, -((r - v_fma(dk, LN2_LO, c)) - f));
  }
  double s = f / (2.0 + f), z = s * s;
  double r = z * v_fma(z, v_fma(z, v_fma(z, v_fma(z, v_fma(z, v_fma(z, LP7, LP6), LP5), LP4), LP3), LP2), LP1);
  if (k == 0) return f - v_fma(-s, hfsq + r, hfsq);
  return v_fma(dk, LN2_HI, -((hfsq - v_fma(s, hfsq + r, v_fma(dk, LN2_LO, c))) - f));
}
//: v_log2
static double v_log2(double x) {
  static const double TWO54 = 1.80143985094819840000e+16, IVLN2HI = 1.44269504072144627571e+00,
    IVLN2LO = 1.67517131648865118353e-10;
  static const double LG1 = 6.666666666666735130e-01, LG2 = 3.999999999940941908e-01,
    LG3 = 2.857142874366239149e-01, LG4 = 2.222219843214978396e-01,
    LG5 = 1.818357216161805012e-01, LG6 = 1.531383769920937332e-01,
    LG7 = 1.479819860511658591e-01;
  int32_t hx = v_high(x);
  int k = 0;
  if (hx < 0x00100000) {
    if (((uint32_t)(hx & 0x7FFFFFFF) | v_low(x)) == 0) return -v_infinity;
    if (hx < 0) return v_nan;
    k -= 54;
    x *= TWO54;
    hx = v_high(x);
  }
  if (hx >= 0x7FF00000) return x + x;
  if (x == 1.0) return 0;
  k += (hx >> 20) - 1023;
  hx &= 0x000FFFFF;
  int32_t i = (hx + 0x95F64) & 0x100000;
  x = v_with_high(x, (uint32_t)(hx | (i ^ 0x3FF00000)));
  k += i >> 20;
  double y = k, f = x - 1.0, hfsq = 0.5 * f * f;
  double s = f / (2.0 + f), z = s * s, w = z * z;
  double t1 = w * v_fma(w, v_fma(w, LG6, LG4), LG2), t2 = z * v_fma(w, v_fma(w, v_fma(w, LG7, LG5), LG3), LG1);
  double r = s * (hfsq + (t2 + t1)), hi = v_cut(f - hfsq), lo = (f - hi) - hfsq + r;
  double most = hi * IVLN2HI, rest = v_fma(lo + hi, IVLN2LO, lo * IVLN2HI);
  w = y + most;
  rest += (y - w) + most;
  return rest + w;
}
//: v_log10
static double v_log10(double x) {
  static const double TWO54 = 1.80143985094819840000e+16, IVLN10 = 4.34294481903251816668e-01,
    LOG10_2HI = 3.01029995663611771306e-01, LOG10_2LO = 3.69423907715893078616e-13;
  int32_t hx = v_high(x);
  int k = 0;
  if (hx < 0x00100000) {
    if (((uint32_t)(hx & 0x7FFFFFFF) | v_low(x)) == 0) return -v_infinity;
    if (hx < 0) return v_nan;
    k -= 54;
    x *= TWO54;
    hx = v_high(x);
  }
  if (hx >= 0x7FF00000) return x + x;
  if (x == 1.0) return 0;
  k += (hx >> 20) - 1023;
  int i = k < 0;
  double y = k + i;
  x = v_with_high(x, (uint32_t)((hx & 0x000FFFFF) | ((0x3FF - i) << 20)));
  return v_fma(y, LOG10_2HI, v_fma(y, LOG10_2LO, IVLN10 * v_log(x)));
}
//: v_cbrt
static double v_cbrt(double x) {
  static const double P0 = 1.87595182427177009643, P1 = -1.88497979543377169875,
    P2 = 1.621429720105354466140, P3 = -0.758397934778766047437, P4 = 0.145996192886612446982;
  uint32_t hx = (uint32_t)v_high(x), sign = hx & 0x80000000u;
  hx ^= sign;
  if (hx >= 0x7FF00000) return x + x;
  double t;
  if (hx < 0x00100000) {
    if ((hx | v_low(x)) == 0) return x;
    t = v_words(0x43500000, 0) * x;
    t = v_words(sign | (((uint32_t)v_high(t) & 0x7FFFFFFF) / 3 + 696219795u), 0);
  } else t = v_words(sign | (hx / 3 + 715094163u), 0);
  double r = (t * t) * (t / x);
  t = t * v_fma((r * r) * r, v_fma(r, P4, P3), v_fma(r, v_fma(r, P2, P1), P0));
  t = v_of_bits((v_bits(t) + 0x80000000u) & UINT64_C(0xFFFFFFFFC0000000));
  double s = t * t, w = t + t;
  r = x / s;
  r = (r - t) / (w + r);
  return v_fma(t, r, t);
}
//: v_sinh
static double v_sinh(double x) {
  static const double KSINH_OVERFLOW = 710.4758600739439, TWO_M28 = 3.725290298461914e-9,
    LOG_MAXD = 709.7822265625, SHUGE = 1.0e307;
  double h = x < 0 ? -0.5 : 0.5, ax = __builtin_fabs(x);
  if (ax < 22.0) {
    if (ax < TWO_M28) return x;
    double t = v_expm1(ax);
    return ax < 1.0 ? h * v_fma(2.0, t, -(t * t / (t + 1.0))) : h * (t + t / (t + 1.0));
  }
  if (ax < LOG_MAXD) return h * v_exp(ax);
  if (ax <= KSINH_OVERFLOW) {
    double w = v_exp(0.5 * ax);
    return h * w * w;
  }
  return x * SHUGE;
}
//: v_cosh
static double v_cosh(double x) {
  static const double KCOSH_OVERFLOW = 710.4758600739439, ONE = 1.0,
    HALF = 0.5;
  int32_t ix = v_high(x) & 0x7FFFFFFF;
  double ax = __builtin_fabs(x);
  if (ix < 0x3FD62E43) {
    double t = v_expm1(ax), w = ONE + t;
    return ix < 0x3C800000 ? w : ONE + (t * t) / (w + w);
  }
  if (ix < 0x40360000) {
    double t = v_exp(ax);
    return v_fma(HALF, t, HALF / t);
  }
  if (ix < 0x40862E42) return HALF * v_exp(ax);
  if (ax <= KCOSH_OVERFLOW) {
    double w = v_exp(HALF * ax);
    return HALF * w * w;
  }
  return x != x ? v_nan : v_infinity;
}
//: v_tanh
static double v_tanh(double x) {
  static const double ONE = 1.0, TWO = 2.0;
  int32_t jx = v_high(x), ix = jx & 0x7FFFFFFF;
  double z = ONE;
  if (x != x) return v_nan;
  if (ix < 0x3E300000) return x;
  if (ix < 0x3FF00000) {
    double t = v_expm1(-TWO * __builtin_fabs(x));
    z = -t / (t + TWO);
  } else if (ix < 0x40360000) z = ONE - TWO / (v_expm1(TWO * __builtin_fabs(x)) + TWO);
  return jx >= 0 ? z : -z;
}
//: v_asinh
static double v_asinh(double x) {
  static const double ONE = 1.00000000000000000000e+00, LN2 = 6.93147180559945286227e-01;
  int32_t hx = v_high(x), ix = hx & 0x7FFFFFFF;
  double t = __builtin_fabs(x), w;
  if (ix >= 0x7FF00000) return x + x;
  if (ix < 0x3E300000) return x;
  if (ix > 0x41B00000) w = v_log(t) + LN2;
  else if (ix > 0x40000000) w = v_log(v_fma(2.0, t, ONE / (__builtin_sqrt(v_fma(x, x, ONE)) + t)));
  else w = v_log1p(t + x * x / (ONE + __builtin_sqrt(ONE + x * x)));
  return hx > 0 ? w : -w;
}
//: v_acosh
static double v_acosh(double x) {
  static const double ONE = 1.0, LN2 = 6.93147180559945286227e-01;
  int32_t hx = v_high(x);
  if (hx < 0x3FF00000) return v_nan;
  if (hx >= 0x7FF00000) return x + x;
  if (hx >= 0x41B00000) return v_log(x) + LN2;
  if (x == 1.0) return 0;
  if (hx > 0x40000000) return v_log(v_fma(2.0, x, -(ONE / (x + __builtin_sqrt(x * x - ONE)))));
  double t = x - ONE;
  return v_log1p(t + __builtin_sqrt(v_fma(2.0, t, t * t)));
}
//: v_atanh
static double v_atanh(double x) {
  double ax = __builtin_fabs(x);
  if (!(ax <= 1.0)) return v_nan;
  if (ax == 1.0) return x > 0 ? v_infinity : -v_infinity;
  if ((v_high(x) & 0x7FFFFFFF) < 0x3E300000) return x;
  double t = ax + ax;
  t = 0.5 * v_log1p(ax < 0.5 ? t + t * ax / (1.0 - ax) : t / (1.0 - ax));
  return v_high(x) >= 0 ? t : -t;
}
//: v_sign
V_INLINE double v_sign(double value) { return value > 0 ? 1 : value < 0 ? -1 : value; }
//: v_half
/* To the nearest number of 16 bits. */
V_INLINE double v_half(double value) {
  double size = __builtin_fabs(value);
  if (!(size < v_infinity) || size == 0) return value;
  if (size >= 65520.0) return __builtin_copysign(v_infinity, value);
  int by = (int)(v_bits(size) >> 52) - 1033;
  double unit = v_of_bits((uint64_t)(1023 + (by < -24 ? -24 : by)) << 52);
  /* No digits are left for a fraction beside 2^52. */
  return __builtin_copysign((size / unit + 4503599627370496.0 - 4503599627370496.0) * unit, value);
}
//: v_hypot
/* As V8: scaled by the largest, so that no square overflows, and Kahan's sum. */
static double v_hypot(const double *values, size_t count) {
  double most = 0, sum = 0, lost = 0;
  bool none = false;
  for (size_t i = 0; i < count; i++) {
    double size = __builtin_fabs(values[i]);
    if (size == v_infinity) return size;
    if (size != size) none = true;
    if (size > most) most = size;
  }
  if (none) return v_nan;
  if (most == 0) return 0;
  for (size_t i = 0; i < count; i++) {
    double part = __builtin_fabs(values[i]) / most, term = part * part - lost, next = sum + term;
    lost = (next - sum) - term;
    sum = next;
  }
  return __builtin_sqrt(sum) * most;
}
//: v_two
/* A number of twice the digits: the sum of two. */
typedef struct { double high, low; } v_two;
V_INLINE v_two v_two_sum(double a, double b) { double s = a + b, t = s - a; return (v_two){ s, (a - (s - t)) + (b - t) }; }
V_INLINE v_two v_two_of(double a, double b) {
  double p = a * b, t = 134217729.0 * a, u = 134217729.0 * b, c = t - (t - a), d = u - (u - b), e = a - c, f = b - d;
  return (v_two){ p, ((c * d - p) + c * f + e * d) + e * f };
}
V_INLINE v_two v_two_add(v_two a, v_two b) {
  v_two s = v_two_sum(a.high, b.high), t = v_two_sum(a.low, b.low);
  s = v_two_sum(s.high, s.low + t.high);
  return v_two_sum(s.high, s.low + t.low);
}
V_INLINE v_two v_two_mul(v_two a, v_two b) {
  v_two p = v_two_of(a.high, b.high);
  return v_two_sum(p.high, p.low + (a.high * b.low + a.low * b.high));
}
V_INLINE v_two v_two_div(v_two a, v_two b) {
  double q = a.high / b.high;
  v_two p = v_two_mul((v_two){ q, 0 }, b), r = v_two_add(a, (v_two){ -p.high, -p.low });
  return v_two_sum(q, r.high / b.high);
}
//: v_pow_alone
/* Where there is no library of C: a ** b for an a above 0 that is not 1, as the number that is nearest. */
static double v_pow_alone(double a, double b) {
  const v_two one = { 1, 0 }, ln2 = { 0x1.62e42fefa39efp-1, 0x1.abc9e3b39803fp-56 };
  int k = 0, by = 0;
  if (a < 2.2250738585072014e-308) { a *= 18014398509481984.0; k = -54; }
  k += (int)(v_bits(a) >> 52) - 1023;
  double m = v_of_bits((v_bits(a) & ((UINT64_C(1) << 52) - 1)) | UINT64_C(1023) << 52);
  if (m > 1.4142135623730951) { m /= 2; k++; }
  v_two made = one;
  if (__builtin_fabs(b) <= 64 && (double)(int)b == b) {
    /* By multiplying, so that what is exact is so. */
    v_two power = { m, 0 };
    for (int left = b < 0 ? -(int)b : (int)b; left; left >>= 1) {
      if (left & 1) made = v_two_mul(made, power);
      power = v_two_mul(power, power);
    }
    if (b < 0) made = v_two_div(one, made);
    by = k * (int)b;
  } else {
    /* log(m) = 2 * (s + s^3 / 3 + s^5 / 5 ...), for s = (m - 1) / (m + 1). */
    v_two s = v_two_div((v_two){ m - 1, 0 }, v_two_sum(m, 1)), square = v_two_mul(s, s), sum = { 0, 0 };
    for (int i = 45; i > 0; i -= 2) sum = v_two_add(v_two_mul(sum, square), v_two_div(one, (v_two){ i, 0 }));
    sum = v_two_mul(v_two_mul(s, sum), (v_two){ 2, 0 });
    sum = v_two_add(v_two_mul(ln2, (v_two){ k, 0 }), sum);
    if (!(__builtin_fabs(b) < 18446744073709551616.0) || __builtin_fabs(b * sum.high) > 800) return (sum.high > 0) == (b > 0) ? v_infinity : 0;
    sum = v_two_mul(sum, (v_two){ b, 0 });
    by = (int)(sum.high * 1.4426950408889634 + (sum.high < 0 ? -0.5 : 0.5));
    sum = v_two_add(sum, v_two_mul(ln2, (v_two){ -by, 0 }));
    for (int i = 26; i > 0; i--) made = v_two_add(v_two_div(v_two_mul(made, sum), (v_two){ i, 0 }), one);
  }
  double value = made.high + made.low;
  by += (int)(v_bits(value) >> 52) - 1023;
  value = v_of_bits((v_bits(value) & ((UINT64_C(1) << 52) - 1)) | UINT64_C(1023) << 52);
  if (by > 1023) return v_infinity;
  if (by >= -1022) return value * v_of_bits((uint64_t)(by + 1023) << 52);
  if (by < -1080) return 0;
  return value * v_of_bits((uint64_t)(by + 1023 + 100) << 52) * 7.888609052210118e-31;
}
//: v_pow
/* a ** b. But for two exponents Node asks the system's library of C, and so does this where there is one: of the
   same numbers, and not of others that the compiler finds better. */
static double v_pow(double a, double b) {
  if (b != b || (__builtin_fabs(a) == 1 && __builtin_fabs(b) == v_infinity)) return v_nan;
  if (b == 2) return a * a;
  if (b == 0.5) return a == -v_infinity ? v_infinity : __builtin_sqrt(a + 0.0);
#if __STDC_HOSTED__
  volatile double base = a, by = b;
  return __builtin_pow(base, by);
#else
  double size = __builtin_fabs(a), far = __builtin_fabs(b);
  if (b == 0) return 1;
  if (a != a) return v_nan;
  bool whole = far >= 9007199254740992.0 || (double)(int64_t)far == far;
  bool odd = whole && far < 9007199254740992.0 && ((int64_t)far & 1);
  double made;
  if (size == 0 || size == v_infinity || far == v_infinity) made = (size > 1) == (b > 0) ? v_infinity : 0;
  else if (a < 0 && !whole) return v_nan;
  else made = size == 1 ? 1 : v_pow_alone(size, b);
  return odd && __builtin_signbit(a) ? -made : made;
#endif
}
