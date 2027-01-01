#include "objects.h"
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

static void show(double x) { uint64_t u; memcpy(&u, &x, 8); printf("%" PRIx64 "\n", u); }

int main(void) {
  for (uint32_t seed = 0; seed < 300; seed++) show(turn(seed * 2654435761u));
  /* An object is a structure of C. */
  Point points[5];
  for (int i = 0; i < 5; i++) points[i] = (Point){ .x = 0, .y = -2.5 };
  show(fill(points, 5, 0.75f));
  for (int i = 0; i < 5; i++) show(far(&points[i]));
  show(9 + 1 * 7 + 1.5 + 9 / 3.0 - -3.5 + 0.5 + 9 * 2);
  return 0;
}
