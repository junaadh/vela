// Prints as JavaScript does, so that the two can be compared.
#include "words.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// The fewest digits that are this number again, which tells it from all others; written as JavaScript has it.
static void number(double value) {
  if (isnan(value)) { printf("NaN"); return; }
  if (isinf(value)) { printf(value > 0 ? "Infinity" : "-Infinity"); return; }
  if (value == 0) { printf(signbit(value) ? "-0" : "0"); return; }
  char text[40];
  int digits = 1;
  do snprintf(text, sizeof text, "%.*e", digits - 1, value); while (strtod(text, 0) != value && digits++ < 17);
  const int power = atoi(strchr(text, 'e') + 1);
  char all[24];
  int count = 0;
  for (char *at = text; *at != 'e'; at++) if (*at >= '0' && *at <= '9') all[count++] = *at;
  all[count] = 0;
  if (value < 0) putchar('-');
  if (power >= 21 || power < -6) {
    printf(count > 1 ? "%c.%se%+d" : "%c%se%+d", all[0], all + 1, power);
  } else if (power < 0) {
    printf("0.%.*s%s", -power - 1, "000000", all);
  } else if (count <= power + 1) {
    printf("%s%.*s", all, power + 1 - count, "00000000000000000000000");
  } else {
    printf("%.*s.%s", power + 1, all, all + power + 1);
  }
}

static void show(const char *name, const double *values, int count) {
  printf("%s", name);
  for (int i = 0; i < count; i++) { putchar(' '); number(values[i]); }
  putchar('\n');
}

static double to[80];
static double *out(void) { for (int i = 0; i < 80; i++) to[i] = -7; return to; }

int main(void) {
  tables(out(), 80);
  show("tables", to, 80);
  const double seeds[] = { 0, 3, -1.5, 1e20 };
  for (int i = 0; i < 4; i++) {
    apart(out(), 80, seeds[i]);
    show("apart", to, 24);
    given(out(), 80, seeds[i]);
    show("given", to, 12);
  }
  double values[10];
  for (int i = 0; i < 10; i++) values[i] = i + 1;
  const double ends[] = { 0, 1, 4, 9, 10, 11, 1e10, 1e300, -0.0, -1, -4, -10, -11, -1e300, 0.9, -0.9, 3.5, -3.5, NAN, INFINITY, -INFINITY };
  for (int i = 0; i < 21; i++) {
    for (int k = 0; k < 21; k++) {
      part(to, 7, values, 10, ends[i], ends[k]);
      show("part", to, 7);
    }
    double some[10];
    memcpy(some, values, sizeof some);
    change(some, 10, ends[i]);
    show("change", some, 10);
  }
  const double wanted[] = { 1, 7, 10, 20 };
  for (int i = 0; i < 4; i++) { const double one = found(values, 10, wanted[i]); show("found", &one, 1); }
  const double numbers[] = { 0, -0.0, 1, -1, 2, -2, 3, 7, -7, 0.5, -0.5, 5.25, 9007199254740991, -9007199254740992.0, 1e300, INFINITY, -INFINITY, NAN };
  for (int i = 0; i < 18; i++) {
    double rests[18];
    for (int k = 0; k < 18; k++) rests[k] = rest(numbers[i], numbers[k]);
    show("rest", rests, 18);
  }
  const int widths[] = { 1, 2, 3, 5, 12, 40 };
  for (int i = 0; i < 6; i++) {
    double picture[24], made[30] = { 0 };
    for (int at = 0; at < 24; at++) picture[at] = (at * 7) % 11 - 3;
    const int length = widths[i] == 5 ? 9 : 30;
    rows(picture, 24, widths[i], made, length);
    show("rows", picture, 24);
    show("rows", made, length);
  }
  const uint64_t large[] = { 1, UINT64_MAX, 5 };
  const float parts[] = { 0.1f, 0.2f, 0.3f };
  const double all = total(large, 3, parts, 3);
  show("total", &all, 1);
  return 0;
}
