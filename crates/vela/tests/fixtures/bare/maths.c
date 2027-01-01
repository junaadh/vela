// As maths.mjs.
#include "maths.h"
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

static uint32_t state;
static uint32_t word(void) { state ^= state << 13; state ^= state >> 17; state ^= state << 5; return state; }
static const double edges[] = { 0, -0.0, 1, -1, 0.5, -0.5, 2, NAN, INFINITY, -INFINITY, 5e-324, 1.7976931348623157e308, 710.3, -745.2, 22, 65520 };
static const double sizes[] = { 1, 4, 100, 2000, 1e-9, 1e6, 1e22, 1e300 };
static double number(void) {
  uint32_t kind = word() % 8;
  if (kind == 0) return edges[word() % 16];
  if (kind == 1) { uint64_t low = word(), bits = (uint64_t)word() << 32 | low; double made; memcpy(&made, &bits, 8); return made; }
  if (kind == 2) return (double)(word() % 400) - 200;
  double size = sizes[word() % 8];
  return (word() / 4294967296.0 - 0.5) * size;
}
int main(void) {
  for (int which = 0; which < 26; which++) {
    uint32_t sum = 2166136261u;
    state = 88172645;
    for (int i = 0; i < 20000; i++) {
      double x = number(), y = number(), made = maths(which, x, y);
      uint64_t bits;
      memcpy(&bits, &made, 8);
      if (made != made) bits = UINT64_C(0x100000001);
      sum = ((sum ^ (uint32_t)bits) * 16777619u ^ (uint32_t)(bits >> 32)) * 16777619u;
    }
    printf("%d %" PRIx32 "\n", which, sum);
  }
  return 0;
}
