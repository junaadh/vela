// ====================================================
// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//
// Developed at SunSoft, a Sun Microsystems, Inc. business.
// Permission to use, copy, modify, and distribute this
// software is freely granted, provided that this notice
// is preserved.
// ====================================================
// Ported from V8's src/base/ieee754.cc.

#![allow(clippy::approx_constant, clippy::excessive_precision)]

//! The functions of `Math`, ported from V8 so that every digit is V8's.

/// `a * b + c`, rounded as Node's own build rounds it: compilers for ARM merge the two
/// operations of one expression into one, those for Intel do not. Where the C++ writes such
/// an expression, so does this.
#[inline(always)]
fn fma(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(target_arch = "aarch64") {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

#[inline(always)]
fn high_i32(d: f64) -> i32 {
    (d.to_bits() >> 32) as i32
}

#[inline(always)]
fn high_u32(d: f64) -> u32 {
    (d.to_bits() >> 32) as u32
}

#[inline(always)]
fn low_u32(d: f64) -> u32 {
    d.to_bits() as u32
}

#[inline(always)]
fn from_words(hi: u32, lo: u32) -> f64 {
    f64::from_bits(((hi as u64) << 32) | lo as u64)
}

#[inline(always)]
fn set_high(d: &mut f64, v: u32) {
    *d = from_words(v, low_u32(*d));
}

#[inline(always)]
fn set_low(d: &mut f64, v: u32) {
    *d = from_words(high_u32(*d), v);
}

#[inline(always)]
fn signaling_nan() -> f64 {
    // What `std::numeric_limits<double>::signaling_NaN()` is, which Node's `Math.log(-1)` gives and
    // a store into bytes shows.
    f64::from_bits(0x7ff4_0000_0000_0000)
}

#[inline(always)]
fn quiet_nan() -> f64 {
    f64::from_bits(0x7ff8_0000_0000_0000)
}

#[inline(always)]
fn nonzero_high(lx: u32) -> u32 {
    (lx | lx.wrapping_neg()) >> 31
}

/// Scale `x` by `2^n`, matching IEEE scalbn for the ranges fdlibm uses.
fn scalbn(x: f64, mut n: i32) -> f64 {
    if x == 0.0 || !x.is_finite() || n == 0 {
        return x;
    }
    let mut y = x;
    if n > 1023 {
        y *= f64::from_bits(0x7fe0_0000_0000_0000); // 2^1023
        n -= 1023;
        if n > 1023 {
            y *= f64::from_bits(0x7fe0_0000_0000_0000);
            n -= 1023;
            if n > 1023 {
                n = 1023;
            }
        }
    } else if n < -1022 {
        // 2^-1022 * 2^53 = 2^-969
        y *= f64::from_bits(0x0010_0000_0000_0000) * f64::from_bits(0x4340_0000_0000_0000);
        n += 1022 - 53;
        if n < -1022 {
            y *= f64::from_bits(0x0010_0000_0000_0000) * f64::from_bits(0x4340_0000_0000_0000);
            n += 1022 - 53;
            if n < -1022 {
                n = -1022;
            }
        }
    }
    y * f64::from_bits(((0x3ff + n) as u64) << 52)
}

const TWO_OVER_PI: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
];

const NPIO2_HW: [i32; 32] = [
    0x3FF921FB, 0x400921FB, 0x4012D97C, 0x401921FB, 0x401F6A7A, 0x4022D97C, 0x4025FDBB, 0x402921FB,
    0x402C463A, 0x402F6A7A, 0x4031475C, 0x4032D97C, 0x40346B9C, 0x4035FDBB, 0x40378FDB, 0x403921FB,
    0x403AB41B, 0x403C463A, 0x403DD85A, 0x403F6A7A, 0x40407E4C, 0x4041475C, 0x4042106C, 0x4042D97C,
    0x4043A28C, 0x40446B9C, 0x404534AC, 0x4045FDBB, 0x4046C6CB, 0x40478FDB, 0x404858EB, 0x404921FB,
];

fn ieee754_rem_pio2(x: f64, y: &mut [f64; 2]) -> i32 {
    const ZERO: f64 = 0.00000000000000000000e+00;
    const HALF: f64 = 5.00000000000000000000e-01;
    const TWO24: f64 = 1.67772160000000000000e+07;
    const INVPIO2: f64 = 6.36619772367581382433e-01;
    const PIO2_1: f64 = 1.57079632673412561417e+00;
    const PIO2_1T: f64 = 6.07710050650619224932e-11;
    const PIO2_2: f64 = 6.07710050630396597660e-11;
    const PIO2_2T: f64 = 2.02226624879595063154e-21;
    const PIO2_3: f64 = 2.02226624871116645580e-21;
    const PIO2_3T: f64 = 8.47842766036889956997e-32;

    let mut z = 0.0;
    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix <= 0x3FE921FB {
        y[0] = x;
        y[1] = 0.0;
        return 0;
    }
    if ix < 0x4002D97C {
        if hx > 0 {
            z = x - PIO2_1;
            if ix != 0x3FF921FB {
                y[0] = z - PIO2_1T;
                y[1] = (z - y[0]) - PIO2_1T;
            } else {
                z -= PIO2_2;
                y[0] = z - PIO2_2T;
                y[1] = (z - y[0]) - PIO2_2T;
            }
            return 1;
        } else {
            z = x + PIO2_1;
            if ix != 0x3FF921FB {
                y[0] = z + PIO2_1T;
                y[1] = (z - y[0]) + PIO2_1T;
            } else {
                z += PIO2_2;
                y[0] = z + PIO2_2T;
                y[1] = (z - y[0]) + PIO2_2T;
            }
            return -1;
        }
    }
    if ix <= 0x413921FB {
        let mut t = x.abs();
        let n = fma(t, INVPIO2, HALF) as i32;
        let fn_ = n as f64;
        let mut r = fma(-fn_, PIO2_1, t);
        let mut w = fn_ * PIO2_1T;
        if n < 32 && ix != NPIO2_HW[(n - 1) as usize] {
            y[0] = r - w;
        } else {
            let j = ix >> 20;
            y[0] = r - w;
            let high = high_u32(y[0]);
            let mut i = j - ((high >> 20) & 0x7FF) as i32;
            if i > 16 {
                t = r;
                w = fn_ * PIO2_2;
                r = t - w;
                w = fma(fn_, PIO2_2T, -((t - r) - w));
                y[0] = r - w;
                let high = high_u32(y[0]);
                i = j - ((high >> 20) & 0x7FF) as i32;
                if i > 49 {
                    t = r;
                    w = fn_ * PIO2_3;
                    r = t - w;
                    w = fma(fn_, PIO2_3T, -((t - r) - w));
                    y[0] = r - w;
                }
            }
        }
        y[1] = (r - y[0]) - w;
        if hx < 0 {
            y[0] = -y[0];
            y[1] = -y[1];
            return -n;
        } else {
            return n;
        }
    }
    if ix >= 0x7FF00000 {
        y[0] = x - x;
        y[1] = y[0];
        return 0;
    }
    let low = low_u32(x);
    set_low(&mut z, low);
    let e0 = (ix >> 20) - 1046;
    set_high(
        &mut z,
        (ix.wrapping_sub(((e0 as u32) << 20) as i32)) as u32,
    );
    let mut tx = [0.0; 3];
    for i in 0..2 {
        tx[i] = (z as i32) as f64;
        z = (z - tx[i]) * TWO24;
    }
    tx[2] = z;
    let mut nx = 3;
    while tx[nx - 1] == ZERO {
        nx -= 1;
    }
    let n = kernel_rem_pio2(&tx, y, e0, nx as i32, 2, &TWO_OVER_PI);
    if hx < 0 {
        y[0] = -y[0];
        y[1] = -y[1];
        return -n;
    }
    n
}

fn kernel_cos(x: f64, y: f64) -> f64 {
    const ONE: f64 = 1.00000000000000000000e+00;
    const C1: f64 = 4.16666666666666019037e-02;
    const C2: f64 = -1.38888888888741095749e-03;
    const C3: f64 = 2.48015872894767294178e-05;
    const C4: f64 = -2.75573143513906633035e-07;
    const C5: f64 = 2.08757232129817482790e-09;
    const C6: f64 = -1.13596475577881948265e-11;

    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;
    if ix < 0x3E400000 {
        if (x as i32) == 0 {
            return ONE;
        }
    }
    let z = x * x;
    let r = z * fma(
        z,
        fma(
            z,
            fma(z, fma(z, fma(z, C6, C5), C4), C3),
            C2,
        ),
        C1,
    );
    if ix < 0x3FD33333 {
        ONE - (fma(0.5, z, -fma(z, r, -(x * y))))
    } else {
        let qx = if ix > 0x3FE90000 {
            0.28125
        } else {
            from_words((ix - 0x00200000) as u32, 0)
        };
        let iz = fma(0.5, z, -qx);
        let a = ONE - qx;
        a - (iz - fma(z, r, -(x * y)))
    }
}

fn kernel_rem_pio2(x: &[f64], y: &mut [f64; 2], e0: i32, nx: i32, prec: i32, ipio2: &[i32]) -> i32 {
    const INIT_JK: [i32; 4] = [2, 3, 4, 6];
    const PIO2: [f64; 8] = [
        1.57079625129699707031e+00,
        7.54978941586159635335e-08,
        5.39030252995776476554e-15,
        3.28200341580791294123e-22,
        1.27065575308067607349e-29,
        1.22933308981111328932e-36,
        2.73370053816464559624e-44,
        2.16741683877804819444e-51,
    ];
    const ZERO: f64 = 0.0;
    const ONE: f64 = 1.0;
    const TWO24: f64 = 1.67772160000000000000e+07;
    const TWON24: f64 = 5.96046447753906250000e-08;

    let jk = INIT_JK[prec as usize];
    let jp = jk;
    let jx = nx - 1;
    let mut jv = (e0 - 3) / 24;
    if jv < 0 {
        jv = 0;
    }
    let mut q0 = e0 - 24 * (jv + 1);

    let mut f = [0.0; 20];
    let mut j = jv - jx;
    let m = jx + jk;
    let mut i = 0;
    while i <= m {
        f[i as usize] = if j < 0 { ZERO } else { ipio2[j as usize] as f64 };
        i += 1;
        j += 1;
    }

    let mut q = [0.0; 20];
    i = 0;
    while i <= jk {
        let mut fw = 0.0;
        let mut jj = 0;
        while jj <= jx {
            fw = fma(x[jj as usize], f[(jx + i - jj) as usize], fw);
            jj += 1;
        }
        q[i as usize] = fw;
        i += 1;
    }

    let mut jz = jk;
    let mut iq = [0i32; 20];
    let mut z;
    let mut n;
    let mut ih;
    loop {
        z = q[jz as usize];
        let mut ii = 0;
        let mut jj = jz;
        while jj > 0 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[ii as usize] = fma(-TWO24, fw, z) as i32;
            z = q[(jj - 1) as usize] + fw;
            ii += 1;
            jj -= 1;
        }

        z = scalbn(z, q0);
        z = fma(-8.0, (z * 0.125).floor(), z);
        n = z as i32;
        z -= n as f64;
        ih = 0;
        if q0 > 0 {
            i = iq[(jz - 1) as usize] >> (24 - q0);
            n += i;
            iq[(jz - 1) as usize] -= i << (24 - q0);
            ih = iq[(jz - 1) as usize] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[(jz - 1) as usize] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }

        if ih > 0 {
            n += 1;
            let mut carry = 0;
            i = 0;
            while i < jz {
                let jv_ = iq[i as usize];
                if carry == 0 {
                    if jv_ != 0 {
                        carry = 1;
                        iq[i as usize] = 0x1000000 - jv_;
                    }
                } else {
                    iq[i as usize] = 0xFFFFFF - jv_;
                }
                i += 1;
            }
            if q0 > 0 {
                match q0 {
                    1 => iq[(jz - 1) as usize] &= 0x7FFFFF,
                    2 => iq[(jz - 1) as usize] &= 0x3FFFFF,
                    _ => {}
                }
            }
            if ih == 2 {
                z = ONE - z;
                if carry != 0 {
                    z -= scalbn(ONE, q0);
                }
            }
        }

        if z == ZERO {
            let mut bits = 0;
            i = jz - 1;
            while i >= jk {
                bits |= iq[i as usize];
                i -= 1;
            }
            if bits == 0 {
                let mut k = 1;
                while jk >= k && iq[(jk - k) as usize] == 0 {
                    k += 1;
                }
                i = jz + 1;
                while i <= jz + k {
                    f[(jx + i) as usize] = ipio2[(jv + i) as usize] as f64;
                    let mut fw = 0.0;
                    let mut jj = 0;
                    while jj <= jx {
                        fw = fma(x[jj as usize], f[(jx + i - jj) as usize], fw);
                        jj += 1;
                    }
                    q[i as usize] = fw;
                    i += 1;
                }
                jz += k;
                continue;
            }
        }
        break;
    }

    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while iq[jz as usize] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = scalbn(z, -q0);
        if z >= TWO24 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[jz as usize] = fma(-TWO24, fw, z) as i32;
            jz += 1;
            q0 += 24;
            iq[jz as usize] = fw as i32;
        } else {
            iq[jz as usize] = z as i32;
        }
    }

    let mut fw = scalbn(ONE, q0);
    i = jz;
    while i >= 0 {
        q[i as usize] = fw * iq[i as usize] as f64;
        fw *= TWON24;
        i -= 1;
    }

    let mut fq = [0.0; 20];
    i = jz;
    while i >= 0 {
        let mut acc = 0.0;
        let mut k = 0;
        while k <= jp && k <= jz - i {
            acc = fma(PIO2[k as usize], q[(i + k) as usize], acc);
            k += 1;
        }
        fq[(jz - i) as usize] = acc;
        i -= 1;
    }

    match prec {
        0 => {
            fw = 0.0;
            i = jz;
            while i >= 0 {
                fw += fq[i as usize];
                i -= 1;
            }
            y[0] = if ih == 0 { fw } else { -fw };
        }
        1 | 2 => {
            fw = 0.0;
            i = jz;
            while i >= 0 {
                fw += fq[i as usize];
                i -= 1;
            }
            y[0] = if ih == 0 { fw } else { -fw };
            fw = fq[0] - fw;
            i = 1;
            while i <= jz {
                fw += fq[i as usize];
                i += 1;
            }
            y[1] = if ih == 0 { fw } else { -fw };
        }
        3 => {
            i = jz;
            while i > 0 {
                fw = fq[(i - 1) as usize] + fq[i as usize];
                fq[i as usize] += fq[(i - 1) as usize] - fw;
                fq[(i - 1) as usize] = fw;
                i -= 1;
            }
            i = jz;
            while i > 1 {
                fw = fq[(i - 1) as usize] + fq[i as usize];
                fq[i as usize] += fq[(i - 1) as usize] - fw;
                fq[(i - 1) as usize] = fw;
                i -= 1;
            }
            fw = 0.0;
            i = jz;
            while i >= 2 {
                fw += fq[i as usize];
                i -= 1;
            }
            if ih == 0 {
                y[0] = fq[0];
                y[1] = fq[1];
            } else {
                y[0] = -fq[0];
                y[1] = -fq[1];
            }
            let _ = fw;
        }
        _ => {}
    }
    n & 7
}

fn kernel_sin(x: f64, y: f64, iy: i32) -> f64 {
    const HALF: f64 = 5.00000000000000000000e-01;
    const S1: f64 = -1.66666666666666324348e-01;
    const S2: f64 = 8.33333333332248946124e-03;
    const S3: f64 = -1.98412698298579493134e-04;
    const S4: f64 = 2.75573137070700676789e-06;
    const S5: f64 = -2.50507602534068634195e-08;
    const S6: f64 = 1.58969099521155010221e-10;

    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;
    if ix < 0x3E400000 {
        if (x as i32) == 0 {
            return x;
        }
    }
    let z = x * x;
    let v = z * x;
    let r = fma(z, fma(z, fma(z, fma(z, S6, S5), S4), S3), S2);
    if iy == 0 {
        fma(v, fma(z, r, S1), x)
    } else {
        let inner = fma(z, fma(HALF, y, -(v * r)), -y);
        x - fma(-v, S1, inner)
    }
}

fn kernel_tan(mut x: f64, mut y: f64, iy: i32) -> f64 {
    const T: [f64; 16] = [
        3.33333333333334091986e-01,
        1.33333333333201242699e-01,
        5.39682539762260521377e-02,
        2.18694882948595424599e-02,
        8.86323982359930005737e-03,
        3.59207910759131235356e-03,
        1.45620945432529025516e-03,
        5.88041240820264096874e-04,
        2.46463134818469906812e-04,
        7.81794442939557092300e-05,
        7.14072491382608190305e-05,
        -1.85586374855275456654e-05,
        2.59073051863633712884e-05,
        1.00000000000000000000e+00,
        7.85398163397448278999e-01,
        3.06161699786838301793e-17,
    ];
    const ONE: f64 = 1.00000000000000000000e+00;
    const PIO4: f64 = 7.85398163397448278999e-01;
    const PIO4LO: f64 = 3.06161699786838301793e-17;

    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix < 0x3E300000 {
        if (x as i32) == 0 {
            let low = low_u32(x);
            if ((ix as u32 | low) | (iy + 1) as u32) == 0 {
                return ONE / x.abs();
            } else if iy == 1 {
                return x;
            } else {
                let mut z = x + y;
                let w = z;
                set_low(&mut z, 0);
                let v = y - (z - x);
                let a = -ONE / w;
                let mut t = a;
                set_low(&mut t, 0);
                let s = fma(t, z, ONE);
                return fma(a, fma(t, v, s), t);
            }
        }
    }
    if ix >= 0x3FE59428 {
        if hx < 0 {
            x = -x;
            y = -y;
        }
        let z = PIO4 - x;
        let w = PIO4LO - y;
        x = z + w;
        y = 0.0;
    }
    let z = x * x;
    let w = z * z;
    let mut r = fma(
        w,
        fma(w, fma(w, fma(w, fma(w, T[11], T[9]), T[7]), T[5]), T[3]),
        T[1],
    );
    let v = z * fma(
        w,
        fma(w, fma(w, fma(w, fma(w, T[12], T[10]), T[8]), T[6]), T[4]),
        T[2],
    );
    let s = z * x;
    r = fma(z, fma(s, r + v, y), y);
    r = fma(T[0], s, r);
    let wsum = x + r;
    if ix >= 0x3FE59428 {
        let v = iy as f64;
        return (1 - ((hx >> 30) & 2)) as f64
            * fma(-2.0, x - (wsum * wsum / (wsum + v) - r), v);
    }
    if iy == 1 {
        return wsum;
    }
    let mut zz = wsum;
    set_low(&mut zz, 0);
    let vv = r - (zz - x);
    let a = -1.0 / wsum;
    let mut t = a;
    set_low(&mut t, 0);
    let ss = fma(t, zz, 1.0);
    fma(a, fma(t, vv, ss), t)
}

pub(crate) fn acos(x: f64) -> f64 {
    const ONE: f64 = 1.00000000000000000000e+00;
    const PI: f64 = 3.14159265358979311600e+00;
    const PIO2_HI: f64 = 1.57079632679489655800e+00;
    const PIO2_LO: f64 = 6.12323399573676603587e-17;
    const PS0: f64 = 1.66666666666666657415e-01;
    const PS1: f64 = -3.25565818622400915405e-01;
    const PS2: f64 = 2.01212532134862925881e-01;
    const PS3: f64 = -4.00555345006794114027e-02;
    const PS4: f64 = 7.91534994289814532176e-04;
    const PS5: f64 = 3.47933107596021167570e-05;
    const QS1: f64 = -2.40339491173441421878e+00;
    const QS2: f64 = 2.02094576023350569471e+00;
    const QS3: f64 = -6.88283971605453293030e-01;
    const QS4: f64 = 7.70381505559019352791e-02;

    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix >= 0x3FF00000 {
        let lx = low_u32(x);
        if ((ix - 0x3FF00000) as u32 | lx) == 0 {
            if hx > 0 {
                return 0.0;
            } else {
                return fma(2.0, PIO2_LO, PI);
            }
        }
        return signaling_nan();
    }
    if ix < 0x3FE00000 {
        if ix <= 0x3C600000 {
            return PIO2_HI + PIO2_LO;
        }
        let z = x * x;
        let p = z * fma(
            z,
            fma(z, fma(z, fma(z, fma(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = fma(
            z,
            fma(z, fma(z, fma(z, QS4, QS3), QS2), QS1),
            ONE,
        );
        let r = p / q;
        PIO2_HI - (x - fma(-x, r, PIO2_LO))
    } else if hx < 0 {
        let z = (ONE + x) * 0.5;
        let p = z * fma(
            z,
            fma(z, fma(z, fma(z, fma(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = fma(
            z,
            fma(z, fma(z, fma(z, QS4, QS3), QS2), QS1),
            ONE,
        );
        let s = z.sqrt();
        let r = p / q;
        let w = fma(r, s, -PIO2_LO);
        fma(-2.0, s + w, PI)
    } else {
        let z = (ONE - x) * 0.5;
        let s = z.sqrt();
        let mut df = s;
        set_low(&mut df, 0);
        let c = fma(-df, df, z) / (s + df);
        let p = z * fma(
            z,
            fma(z, fma(z, fma(z, fma(z, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = fma(
            z,
            fma(z, fma(z, fma(z, QS4, QS3), QS2), QS1),
            ONE,
        );
        let r = p / q;
        let w = fma(r, s, c);
        2.0 * (df + w)
    }
}

pub(crate) fn acosh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const LN2: f64 = 6.93147180559945286227e-01;
    let hx = high_i32(x);
    let lx = low_u32(x);
    if hx < 0x3FF00000 {
        signaling_nan()
    } else if hx >= 0x41B00000 {
        if hx >= 0x7FF00000 {
            x + x
        } else {
            log(x) + LN2
        }
    } else if ((hx - 0x3FF00000) as u32 | lx) == 0 {
        0.0
    } else if hx > 0x40000000 {
        let t = x * x;
        log(fma(2.0, x, -(ONE / (x + (t - ONE).sqrt()))))
    } else {
        let t = x - ONE;
        log1p(t + fma(2.0, t, t * t).sqrt())
    }
}

pub(crate) fn asin(x: f64) -> f64 {
    const ONE: f64 = 1.00000000000000000000e+00;
    const HUGE: f64 = 1.000e+300;
    const PIO2_HI: f64 = 1.57079632679489655800e+00;
    const PIO2_LO: f64 = 6.12323399573676603587e-17;
    const PIO4_HI: f64 = 7.85398163397448278999e-01;
    const PS0: f64 = 1.66666666666666657415e-01;
    const PS1: f64 = -3.25565818622400915405e-01;
    const PS2: f64 = 2.01212532134862925881e-01;
    const PS3: f64 = -4.00555345006794114027e-02;
    const PS4: f64 = 7.91534994289814532176e-04;
    const PS5: f64 = 3.47933107596021167570e-05;
    const QS1: f64 = -2.40339491173441421878e+00;
    const QS2: f64 = 2.02094576023350569471e+00;
    const QS3: f64 = -6.88283971605453293030e-01;
    const QS4: f64 = 7.70381505559019352791e-02;

    let mut t = 0.0;
    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix >= 0x3FF00000 {
        let lx = low_u32(x);
        if ((ix - 0x3FF00000) as u32 | lx) == 0 {
            return fma(x, PIO2_HI, x * PIO2_LO);
        }
        return signaling_nan();
    } else if ix < 0x3FE00000 {
        if ix < 0x3E400000 {
            if HUGE + x > ONE {
                return x;
            }
        } else {
            t = x * x;
        }
        let p = t * fma(
            t,
            fma(t, fma(t, fma(t, fma(t, PS5, PS4), PS3), PS2), PS1),
            PS0,
        );
        let q = fma(
            t,
            fma(t, fma(t, fma(t, QS4, QS3), QS2), QS1),
            ONE,
        );
        let w = p / q;
        return fma(x, w, x);
    }
    let w0 = ONE - x.abs();
    t = w0 * 0.5;
    let p0 = t * fma(
        t,
        fma(t, fma(t, fma(t, fma(t, PS5, PS4), PS3), PS2), PS1),
        PS0,
    );
    let q0 = fma(
        t,
        fma(t, fma(t, fma(t, QS4, QS3), QS2), QS1),
        ONE,
    );
    let s = t.sqrt();
    let result = if ix >= 0x3FEF3333 {
        let w = p0 / q0;
        PIO2_HI - fma(2.0, fma(s, w, s), -PIO2_LO)
    } else {
        let mut w = s;
        set_low(&mut w, 0);
        let c = fma(-w, w, t) / (s + w);
        let r = p0 / q0;
        let p = fma(2.0 * s, r, -fma(-2.0, c, PIO2_LO));
        let q = fma(-2.0, w, PIO4_HI);
        PIO4_HI - (p - q)
    };
    if hx > 0 { result } else { -result }
}

pub(crate) fn asinh(x: f64) -> f64 {
    const ONE: f64 = 1.00000000000000000000e+00;
    const LN2: f64 = 6.93147180559945286227e-01;
    const HUGE: f64 = 1.00000000000000000000e+300;

    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix >= 0x7FF00000 {
        return x + x;
    }
    if ix < 0x3E300000 {
        if HUGE + x > ONE {
            return x;
        }
    }
    let w = if ix > 0x41B00000 {
        log(x.abs()) + LN2
    } else if ix > 0x40000000 {
        let t = x.abs();
        log(fma(2.0, t, ONE / (fma(x, x, ONE).sqrt() + t)))
    } else {
        let t = x * x;
        log1p(x.abs() + t / (ONE + (ONE + t).sqrt()))
    };
    if hx > 0 { w } else { -w }
}

pub(crate) fn atan(x: f64) -> f64 {
    const ATANHI: [f64; 4] = [
        4.63647609000806093515e-01,
        7.85398163397448278999e-01,
        9.82793723247329054082e-01,
        1.57079632679489655800e+00,
    ];
    const ATANLO: [f64; 4] = [
        2.26987774529616870924e-17,
        3.06161699786838301793e-17,
        1.39033110312309984516e-17,
        6.12323399573676603587e-17,
    ];
    const AT: [f64; 11] = [
        3.33333333333329318027e-01,
        -1.99999999998764832476e-01,
        1.42857142725034663711e-01,
        -1.11111104054623557880e-01,
        9.09088713343650656196e-02,
        -7.69187620504482999495e-02,
        6.66107313738753120669e-02,
        -5.83357013379057348645e-02,
        4.97687799461593236017e-02,
        -3.65315727442169155270e-02,
        1.62858201153657823623e-02,
    ];
    const ONE: f64 = 1.0;
    const HUGE: f64 = 1.0e300;

    let hx = high_i32(x);
    let ix = hx & 0x7FFFFFFF;
    if ix >= 0x44100000 {
        let low = low_u32(x);
        if ix > 0x7FF00000 || (ix == 0x7FF00000 && low != 0) {
            return x + x;
        }
        if hx > 0 {
            return ATANHI[3] + ATANLO[3];
        } else {
            return -ATANHI[3] - ATANLO[3];
        }
    }
    let mut x = x;
    let id;
    if ix < 0x3FDC0000 {
        if ix < 0x3E400000 {
            if HUGE + x > ONE {
                return x;
            }
        }
        id = -1;
    } else {
        x = x.abs();
        if ix < 0x3FF30000 {
            if ix < 0x3FE60000 {
                id = 0;
                x = fma(2.0, x, -ONE) / (2.0 + x);
            } else {
                id = 1;
                x = (x - ONE) / (x + ONE);
            }
        } else if ix < 0x40038000 {
            id = 2;
            x = (x - 1.5) / fma(1.5, x, ONE);
        } else {
            id = 3;
            x = -1.0 / x;
        }
    }
    let z = x * x;
    let w = z * z;
    let s1 = z * fma(
        w,
        fma(w, fma(w, fma(w, fma(w, AT[10], AT[8]), AT[6]), AT[4]), AT[2]),
        AT[0],
    );
    let s2 = w * fma(
        w,
        fma(w, fma(w, fma(w, AT[9], AT[7]), AT[5]), AT[3]),
        AT[1],
    );
    if id < 0 {
        fma(-x, s1 + s2, x)
    } else {
        let z = ATANHI[id as usize] - (fma(x, s1 + s2, -ATANLO[id as usize]) - x);
        if hx < 0 { -z } else { z }
    }
}

pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const ZERO: f64 = 0.0;
    const PI_O_4: f64 = 7.8539816339744827900E-01;
    const PI_O_2: f64 = 1.5707963267948965580E+00;
    const PI: f64 = 3.1415926535897931160E+00;
    const PI_LO: f64 = 1.2246467991473531772E-16;

    let hx = high_i32(x);
    let lx = low_u32(x);
    let ix = hx & 0x7FFFFFFF;
    let hy = high_i32(y);
    let ly = low_u32(y);
    let iy = hy & 0x7FFFFFFF;
    if ((ix as u32 | nonzero_high(lx)) > 0x7FF00000) || ((iy as u32 | nonzero_high(ly)) > 0x7FF00000)
    {
        return x + y;
    }
    if (hx.wrapping_sub(0x3FF00000) as u32 | lx) == 0 {
        return atan(y);
    }
    let mut m = ((hy >> 31) & 1) | ((hx >> 30) & 2);

    if (iy as u32 | ly) == 0 {
        return match m {
            0 | 1 => y,
            2 => PI + TINY,
            _ => -PI - TINY,
        };
    }
    if (ix as u32 | lx) == 0 {
        return if hy < 0 { -PI_O_2 - TINY } else { PI_O_2 + TINY };
    }
    if ix == 0x7FF00000 {
        if iy == 0x7FF00000 {
            return match m {
                0 => PI_O_4 + TINY,
                1 => -PI_O_4 - TINY,
                2 => fma(3.0, PI_O_4, TINY),
                _ => fma(-3.0, PI_O_4, -TINY),
            };
        } else {
            return match m {
                0 => ZERO,
                1 => -ZERO,
                2 => PI + TINY,
                _ => -PI - TINY,
            };
        }
    }
    if iy == 0x7FF00000 {
        return if hy < 0 { -PI_O_2 - TINY } else { PI_O_2 + TINY };
    }

    let k = (iy - ix) >> 20;
    let z = if k > 60 {
        m &= 1;
        fma(0.5, PI_LO, PI_O_2)
    } else if hx < 0 && k < -60 {
        0.0
    } else {
        atan((y / x).abs())
    };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

pub(crate) fn cos(x: f64) -> f64 {
    let mut y = [0.0; 2];
    let z = 0.0;
    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;
    if ix <= 0x3FE921FB {
        kernel_cos(x, z)
    } else if ix >= 0x7FF00000 {
        x - x
    } else {
        let n = ieee754_rem_pio2(x, &mut y);
        match n & 3 {
            0 => kernel_cos(y[0], y[1]),
            1 => -kernel_sin(y[0], y[1], 1),
            2 => -kernel_cos(y[0], y[1]),
            _ => kernel_sin(y[0], y[1], 1),
        }
    }
}

pub(crate) fn exp(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HALF: [f64; 2] = [0.5, -0.5];
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const U_THRESHOLD: f64 = -7.45133219101941108420e+02;
    const LN2HI: [f64; 2] = [6.93147180369123816490e-01, -6.93147180369123816490e-01];
    const LN2LO: [f64; 2] = [1.90821492927058770002e-10, -1.90821492927058770002e-10];
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const P1: f64 = 1.66666666666666019037e-01;
    const P2: f64 = -2.77777777770155933842e-03;
    const P3: f64 = 6.61375632143793436117e-05;
    const P4: f64 = -1.65339022054652515390e-06;
    const P5: f64 = 4.13813679705723846039e-08;
    const E: f64 = 2.718281828459045;
    const HUGE: f64 = 1.0e+300;
    const TWOM1000: f64 = 9.33263618503218878990e-302;
    const TWO1023: f64 = 8.988465674311579539e307;

    let mut hi = 0.0;
    let mut lo = 0.0;
    let mut k = 0i32;
    let mut hx = high_u32(x);
    let xsb = (hx >> 31) & 1;
    hx &= 0x7FFFFFFF;

    if hx >= 0x40862E42 {
        if hx >= 0x7FF00000 {
            let lx = low_u32(x);
            if ((hx & 0xFFFFF) | lx) != 0 {
                return x + x;
            } else {
                return if xsb == 0 { x } else { 0.0 };
            }
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000;
        }
    }

    let mut x = x;
    if hx > 0x3FD62E42 {
        if hx < 0x3FF0A2B2 {
            if x == 1.0 {
                return E;
            }
            hi = x - LN2HI[xsb as usize];
            lo = LN2LO[xsb as usize];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = fma(INVLN2, x, HALF[xsb as usize]) as i32;
            let t = k as f64;
            hi = fma(-t, LN2HI[0], x);
            lo = t * LN2LO[0];
        }
        x = hi - lo;
    } else if hx < 0x3E300000 {
        if HUGE + x > ONE {
            return ONE + x;
        }
    } else {
        k = 0;
    }

    let t = x * x;
    let twopk = if k >= -1021 {
        from_words(
            (0x3FF00000i32.wrapping_add(((k as u32) << 20) as i32)) as u32,
            0,
        )
    } else {
        from_words(
            0x3FF00000u32.wrapping_add(((k + 1000) as u32) << 20),
            0,
        )
    };
    let c = fma(
        -t,
        fma(t, fma(t, fma(t, fma(t, P5, P4), P3), P2), P1),
        x,
    );
    if k == 0 {
        return ONE - ((x * c) / (c - 2.0) - x);
    }
    let y = ONE - ((lo - (x * c) / (2.0 - c)) - hi);
    if k >= -1021 {
        if k == 1024 {
            y * 2.0 * TWO1023
        } else {
            y * twopk
        }
    } else {
        y * twopk * TWOM1000
    }
}

pub(crate) fn atanh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HUGE: f64 = 1e300;
    const ZERO: f64 = 0.0;

    let hx = high_i32(x);
    let lx = low_u32(x);
    let ix = hx & 0x7FFFFFFF;
    if ((ix as u32) | nonzero_high(lx)) > 0x3FF00000 {
        return signaling_nan();
    }
    if ix == 0x3FF00000 {
        return if x > 0.0 {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        };
    }
    if ix < 0x3E300000 && (HUGE + x) > ZERO {
        return x;
    }
    let mut x = x;
    set_high(&mut x, ix as u32);
    let t = if ix < 0x3FE00000 {
        let t = x + x;
        0.5 * log1p(t + t * x / (ONE - x))
    } else {
        0.5 * log1p((x + x) / (ONE - x))
    };
    if hx >= 0 { t } else { -t }
}

pub(crate) fn log(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LG1: f64 = 6.666666666666735130e-01;
    const LG2: f64 = 3.999999999940941908e-01;
    const LG3: f64 = 2.857142874366239149e-01;
    const LG4: f64 = 2.222219843214978396e-01;
    const LG5: f64 = 1.818357216161805012e-01;
    const LG6: f64 = 1.531383769920937332e-01;
    const LG7: f64 = 1.479819860511658591e-01;
    const ZERO: f64 = 0.0;

    let mut x = x;
    let mut hx = high_i32(x);
    let lx = low_u32(x);
    let mut k = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7FFFFFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return signaling_nan();
        }
        k -= 54;
        x *= TWO54;
        hx = high_i32(x);
    }
    if hx >= 0x7FF00000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000FFFFF;
    let i = (hx + 0x95F64) & 0x100000;
    set_high(&mut x, (hx | (i ^ 0x3FF00000)) as u32);
    k += i >> 20;
    let f = x - 1.0;
    if (0x000FFFFF & (2 + hx)) < 3 {
        if f == ZERO {
            if k == 0 {
                return ZERO;
            } else {
                let dk = k as f64;
                return fma(dk, LN2_HI, dk * LN2_LO);
            }
        }
        let r = f * f * fma(-0.33333333333333333, f, 0.5);
        if k == 0 {
            return f - r;
        } else {
            let dk = k as f64;
            return fma(dk, LN2_HI, -(fma(-dk, LN2_LO, r) - f));
        }
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    let mut i = hx - 0x6147A;
    let w = z * z;
    let j = 0x6B851 - hx;
    let t1 = w * fma(w, fma(w, LG6, LG4), LG2);
    let t2 = z * fma(w, fma(w, fma(w, LG7, LG5), LG3), LG1);
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - fma(-s, hfsq + r, hfsq)
        } else {
            fma(dk, LN2_HI, -((hfsq - fma(s, hfsq + r, dk * LN2_LO)) - f))
        }
    } else if k == 0 {
        fma(-s, f - r, f)
    } else {
        fma(dk, LN2_HI, -(fma(s, f - r, -(dk * LN2_LO)) - f))
    }
}

pub(crate) fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const TWO54: f64 = 1.80143985094819840000e+16;
    const LP1: f64 = 6.666666666666735130e-01;
    const LP2: f64 = 3.999999999940941908e-01;
    const LP3: f64 = 2.857142874366239149e-01;
    const LP4: f64 = 2.222219843214978396e-01;
    const LP5: f64 = 1.818357216161805012e-01;
    const LP6: f64 = 1.531383769920937332e-01;
    const LP7: f64 = 1.479819860511658591e-01;
    const ZERO: f64 = 0.0;

    let hx = high_i32(x);
    let ax = hx & 0x7FFFFFFF;
    let mut k = 1;
    let mut f = 0.0;
    let mut hu = 0;
    let mut c = 0.0;
    if hx < 0x3FDA827A {
        if ax >= 0x3FF00000 {
            if x == -1.0 {
                return f64::NEG_INFINITY;
            } else {
                return signaling_nan();
            }
        }
        if ax < 0x3E200000 {
            if TWO54 + x > ZERO && ax < 0x3C900000 {
                return x;
            } else {
                return fma(-(x * x), 0.5, x);
            }
        }
        if hx > 0 || hx <= 0xBFD2BEC4u32 as i32 {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7FF00000 {
        return x + x;
    }
    if k != 0 {
        let mut u;
        if hx < 0x43400000 {
            u = 1.0 + x;
            hu = high_i32(u);
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = high_i32(u);
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000FFFFF;
        if hu < 0x6A09E {
            set_high(&mut u, (hu | 0x3FF00000) as u32);
        } else {
            k += 1;
            set_high(&mut u, (hu | 0x3FE00000) as u32);
            hu = (0x00100000 - hu) >> 2;
        }
        f = u - 1.0;
    }
    let hfsq = 0.5 * f * f;
    if hu == 0 {
        if f == ZERO {
            if k == 0 {
                return ZERO;
            } else {
                c = fma(k as f64, LN2_LO, c);
                return fma(k as f64, LN2_HI, c);
            }
        }
        let r = hfsq * fma(-0.66666666666666666, f, 1.0);
        if k == 0 {
            return f - r;
        } else {
            return fma(k as f64, LN2_HI, -((r - fma(k as f64, LN2_LO, c)) - f));
        }
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * fma(
        z,
        fma(z, fma(z, fma(z, fma(z, fma(z, LP7, LP6), LP5), LP4), LP3), LP2),
        LP1,
    );
    if k == 0 {
        f - fma(-s, hfsq + r, hfsq)
    } else {
        fma(
            k as f64,
            LN2_HI,
            -((hfsq - fma(s, hfsq + r, fma(k as f64, LN2_LO, c))) - f),
        )
    }
}

fn k_log1p(f: f64) -> f64 {
    const LG1: f64 = 6.666666666666735130e-01;
    const LG2: f64 = 3.999999999940941908e-01;
    const LG3: f64 = 2.857142874366239149e-01;
    const LG4: f64 = 2.222219843214978396e-01;
    const LG5: f64 = 1.818357216161805012e-01;
    const LG6: f64 = 1.531383769920937332e-01;
    const LG7: f64 = 1.479819860511658591e-01;

    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * fma(w, fma(w, LG6, LG4), LG2);
    let t2 = z * fma(w, fma(w, fma(w, LG7, LG5), LG3), LG1);
    let r = t2 + t1;
    let hfsq = 0.5 * f * f;
    s * (hfsq + r)
}

pub(crate) fn log2(x: f64) -> f64 {
    const TWO54: f64 = 1.80143985094819840000e+16;
    const IVLN2HI: f64 = 1.44269504072144627571e+00;
    const IVLN2LO: f64 = 1.67517131648865118353e-10;

    let mut x = x;
    let mut hx = high_i32(x);
    let lx = low_u32(x);
    let mut k = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7FFFFFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return signaling_nan();
        }
        k -= 54;
        x *= TWO54;
        hx = high_i32(x);
    }
    if hx >= 0x7FF00000 {
        return x + x;
    }
    if hx == 0x3FF00000 && lx == 0 {
        return 0.0;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000FFFFF;
    let i = (hx + 0x95F64) & 0x100000;
    set_high(&mut x, (hx | (i ^ 0x3FF00000)) as u32);
    k += i >> 20;
    let y = k as f64;
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let r = k_log1p(f);

    let mut hi = f - hfsq;
    set_low(&mut hi, 0);
    let lo = (f - hi) - hfsq + r;
    let val_hi = hi * IVLN2HI;
    let mut val_lo = fma(lo + hi, IVLN2LO, lo * IVLN2HI);

    let w = y + val_hi;
    val_lo += (y - w) + val_hi;
    let val_hi = w;
    val_lo + val_hi
}

pub(crate) fn log10(x: f64) -> f64 {
    const TWO54: f64 = 1.80143985094819840000e+16;
    const IVLN10: f64 = 4.34294481903251816668e-01;
    const LOG10_2HI: f64 = 3.01029995663611771306e-01;
    const LOG10_2LO: f64 = 3.69423907715893078616e-13;

    let mut x = x;
    let mut hx = high_i32(x);
    let mut lx = low_u32(x);
    let mut k = 0;
    if hx < 0x00100000 {
        if ((hx & 0x7FFFFFFF) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return quiet_nan();
        }
        k -= 54;
        x *= TWO54;
        hx = high_i32(x);
        lx = low_u32(x);
    }
    if hx >= 0x7FF00000 {
        return x + x;
    }
    if hx == 0x3FF00000 && lx == 0 {
        return 0.0;
    }
    k += (hx >> 20) - 1023;

    let i = ((k as u32) & 0x80000000) >> 31;
    hx = (hx & 0x000FFFFF) | (((0x3FF - i as i32) << 20));
    let y = (k + i as i32) as f64;
    set_high(&mut x, hx as u32);
    set_low(&mut x, lx);

    let z = fma(y, LOG10_2LO, IVLN10 * log(x));
    fma(y, LOG10_2HI, z)
}

pub(crate) fn expm1(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const TINY: f64 = 1.0e-300;
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const Q1: f64 = -3.33333333333331316428e-02;
    const Q2: f64 = 1.58730158725481460165e-03;
    const Q3: f64 = -7.93650757867487942473e-05;
    const Q4: f64 = 4.00821782732936239552e-06;
    const Q5: f64 = -2.01099218183624371326e-07;
    const HUGE: f64 = 1.0e+300;

    let mut hx = high_u32(x);
    let xsb = (hx & 0x80000000) as i32;
    hx &= 0x7FFFFFFF;

    if hx >= 0x4043687A {
        if hx >= 0x40862E42 {
            if hx >= 0x7FF00000 {
                let low = low_u32(x);
                if ((hx & 0xFFFFF) | low) != 0 {
                    return x + x;
                } else {
                    return if xsb == 0 { x } else { -1.0 };
                }
            }
            if x > O_THRESHOLD {
                return HUGE * HUGE;
            }
        }
        if xsb != 0 {
            if x + TINY < 0.0 {
                return TINY - ONE;
            }
        }
    }

    let mut x = x;
    let mut c = 0.0;
    let k: i32;
    if hx > 0x3FD62E42 {
        let hi;
        let lo;
        if hx < 0x3FF0A2B2 {
            if xsb == 0 {
                hi = x - LN2_HI;
                lo = LN2_LO;
                k = 1;
            } else {
                hi = x + LN2_HI;
                lo = -LN2_LO;
                k = -1;
            }
        } else {
            k = fma(INVLN2, x, if xsb == 0 { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            hi = fma(-t, LN2_HI, x);
            lo = t * LN2_LO;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x3C900000 {
        let t = HUGE + x;
        return x - (t - (HUGE + x));
    } else {
        k = 0;
    }

    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = fma(
        hxs,
        fma(hxs, fma(hxs, fma(hxs, fma(hxs, Q5, Q4), Q3), Q2), Q1),
        ONE,
    );
    let t = fma(-r1, hfx, 3.0);
    let mut e = hxs * ((r1 - t) / fma(-x, t, 6.0));
    if k == 0 {
        return x - fma(x, e, -hxs);
    }
    let twopk = from_words(
        (0x3FF00000i32.wrapping_add(((k as u32) << 20) as i32)) as u32,
        0,
    );
    e = fma(x, e - c, -c);
    e -= hxs;
    if k == -1 {
        return fma(0.5, x - e, -0.5);
    }
    if k == 1 {
        if x < -0.25 {
            return -2.0 * (e - (x + 0.5));
        } else {
            return fma(2.0, x - e, ONE);
        }
    }
    if k <= -2 || k > 56 {
        let mut y = ONE - (e - x);
        if k == 1024 {
            y = y * 2.0 * 8.98846567431158e+307;
        } else {
            y = y * twopk;
        }
        return y - ONE;
    }
    let mut t = ONE;
    if k < 20 {
        set_high(&mut t, (0x3FF00000 - (0x200000 >> k)) as u32);
        let y = t - (e - x);
        y * twopk
    } else {
        set_high(&mut t, ((0x3FF - k) << 20) as u32);
        let mut y = x - (e + t);
        y += ONE;
        y * twopk
    }
}

pub(crate) fn cbrt(x: f64) -> f64 {
    const B1: u32 = 715094163;
    const B2: u32 = 696219795;
    const P0: f64 = 1.87595182427177009643;
    const P1: f64 = -1.88497979543377169875;
    const P2: f64 = 1.621429720105354466140;
    const P3: f64 = -0.758397934778766047437;
    const P4: f64 = 0.145996192886612446982;

    let hx0 = high_i32(x);
    let low = low_u32(x);
    let sign = (hx0 as u32) & 0x80000000;
    let hx = (hx0 as u32) ^ sign;
    if hx >= 0x7FF00000 {
        return x + x;
    }

    let mut t = 0.0;
    if hx < 0x00100000 {
        if (hx | low) == 0 {
            return x;
        }
        set_high(&mut t, 0x43500000);
        t *= x;
        let high = high_u32(t);
        t = from_words(sign | ((high & 0x7FFFFFFF) / 3 + B2), 0);
    } else {
        t = from_words(sign | (hx / 3 + B1), 0);
    }

    let r = (t * t) * (t / x);
    t = t * fma((r * r) * r, fma(r, P4, P3), fma(r, fma(r, P2, P1), P0));

    let bits = t.to_bits().wrapping_add(0x80000000) & 0xFFFFFFFFC0000000;
    t = f64::from_bits(bits);

    let s = t * t;
    let mut r = x / s;
    let w = t + t;
    r = (r - t) / (w + r);
    t = fma(t, r, t);
    t
}

pub(crate) fn sin(x: f64) -> f64 {
    let mut y = [0.0; 2];
    let z = 0.0;
    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;
    if ix <= 0x3FE921FB {
        kernel_sin(x, z, 0)
    } else if ix >= 0x7FF00000 {
        x - x
    } else {
        let n = ieee754_rem_pio2(x, &mut y);
        match n & 3 {
            0 => kernel_sin(y[0], y[1], 1),
            1 => kernel_cos(y[0], y[1]),
            2 => -kernel_sin(y[0], y[1], 1),
            _ => -kernel_cos(y[0], y[1]),
        }
    }
}

pub(crate) fn tan(x: f64) -> f64 {
    let mut y = [0.0; 2];
    let z = 0.0;
    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;
    if ix <= 0x3FE921FB {
        kernel_tan(x, z, 1)
    } else if ix >= 0x7FF00000 {
        x - x
    } else {
        let n = ieee754_rem_pio2(x, &mut y);
        kernel_tan(y[0], y[1], 1 - ((n & 1) << 1))
    }
}

pub(crate) fn cosh(x: f64) -> f64 {
    const KCOSH_OVERFLOW: f64 = 710.4758600739439;
    const ONE: f64 = 1.0;
    const HALF: f64 = 0.5;
    const HUGE: f64 = 1.0e+300;

    let mut ix = high_i32(x);
    ix &= 0x7FFFFFFF;

    if ix < 0x3FD62E43 {
        let t = expm1(x.abs());
        let w = ONE + t;
        if ix < 0x3C800000 {
            return w;
        }
        return ONE + (t * t) / (w + w);
    }
    if ix < 0x40360000 {
        let t = exp(x.abs());
        return fma(HALF, t, HALF / t);
    }
    if ix < 0x40862E42 {
        return HALF * exp(x.abs());
    }
    if x.abs() <= KCOSH_OVERFLOW {
        let w = exp(HALF * x.abs());
        let t = HALF * w;
        return t * w;
    }
    if ix >= 0x7FF00000 {
        return x * x;
    }
    HUGE * HUGE
}

pub(crate) fn sinh(x: f64) -> f64 {
    const KSINH_OVERFLOW: f64 = 710.4758600739439;
    const TWO_M28: f64 = 3.725290298461914e-9;
    const LOG_MAXD: f64 = 709.7822265625;
    const SHUGE: f64 = 1.0e307;

    let h = if x < 0.0 { -0.5 } else { 0.5 };
    let ax = x.abs();
    if ax < 22.0 {
        if ax < TWO_M28 {
            return x;
        }
        let t = expm1(ax);
        if ax < 1.0 {
            return h * fma(2.0, t, -(t * t / (t + 1.0)));
        }
        return h * (t + t / (t + 1.0));
    }
    if ax < LOG_MAXD {
        return h * exp(ax);
    }
    if ax <= KSINH_OVERFLOW {
        let w = exp(0.5 * ax);
        let t = h * w;
        return t * w;
    }
    x * SHUGE
}

pub(crate) fn tanh(x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const ONE: f64 = 1.0;
    const TWO: f64 = 2.0;
    const HUGE: f64 = 1.0e300;

    let jx = high_i32(x);
    let ix = jx & 0x7FFFFFFF;

    if ix >= 0x7FF00000 {
        if jx >= 0 {
            return ONE / x + ONE;
        } else {
            return ONE / x - ONE;
        }
    }

    let z = if ix < 0x40360000 {
        if ix < 0x3E300000 {
            if HUGE + x > ONE {
                return x;
            }
        }
        if ix >= 0x3FF00000 {
            let t = expm1(TWO * x.abs());
            ONE - TWO / (t + TWO)
        } else {
            let t = expm1(-TWO * x.abs());
            -t / (t + TWO)
        }
    } else {
        ONE - TINY
    };
    if jx >= 0 { z } else { -z }
}
