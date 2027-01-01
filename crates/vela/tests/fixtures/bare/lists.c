// As lists.mjs.
#include "lists.h"
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

int main(void) {
  static const double by[] = { 0, 1, 2, -1, 0.5, NAN, 3, 1e9 };
  static const char *const names[] = { "0", "1", "2", "-1", "0.5", "NaN", "3", "1000000000" };
  static const int32_t heights[] = { -1, 0, 1, 3, 6, 14 };
  for (int at = 0; at < 8; at++) {
    uint32_t sum = 2166136261u;
    for (uint32_t seed = 0; seed < 200; seed++) {
      for (int h = 0; h < 6; h++) {
        double made = run(seed, heights[h], by[at]);
        uint64_t bits;
        memcpy(&bits, &made, 8);
        if (made != made) bits = UINT64_C(0x100000001);
        sum = ((sum ^ (uint32_t)bits) * 16777619u ^ (uint32_t)(bits >> 32)) * 16777619u;
      }
    }
    printf("%s %" PRIx32 "\n", names[at], sum);
  }
  return 0;
}
