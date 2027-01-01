// As big.mjs. With a number, it does one thing that 64 bits do not hold.
#include "big.h"
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint32_t state = 88172645;
static uint32_t word(void) { state ^= state << 13; state ^= state >> 17; state ^= state << 5; return state; }
#define TOP (UINT64_C(1) << 63)
static const uint64_t edges[] = { 0, 1, 2, 10, 0xff, 0x7fffffff, 0xffffffff, UINT64_C(1) << 32, UINT64_C(1) << 53, TOP - 1, TOP, TOP + 1, UINT64_MAX, UINT64_MAX - 1, 7, UINT64_MAX - 999 };
static uint64_t number(void) {
  uint32_t kind = word() % 4;
  if (kind == 0) return edges[word() % 16];
  uint64_t high = word(), made = high << 32 | word();
  return kind == 1 ? made >> (word() % 64) : made;
}
static uint64_t sum;
static void add(uint64_t value) { sum = (sum ^ value) * UINT64_C(0x100000001b3); }
static void say(const char *name) { printf("%s %" PRIx64 "\n", name, sum); sum = 0; }
int main(int argc, char **argv) {
  if (argc > 1) {
    int which = atoi(argv[1]);
    printf("%" PRIx64 "\n", stops(which, which == 3 || which == 1 ? 1 : UINT64_MAX, which == 3 ? 0 : 2, INT64_MIN));
    return 0;
  }
  char name[32];
  for (int which = 0; which < 23; which++) {
    for (int i = 0; i < 5000; i++) { uint64_t a = number(), b = number(); add(whole(which, a, b, word() % 70)); }
    snprintf(name, sizeof name, "whole %d", which);
    say(name);
    for (int i = 0; i < 5000; i++) { int64_t a = (int64_t)number(), b = (int64_t)number(); uint64_t c = number(); add((uint64_t)below(which, a, b, c, word() % 70)); }
    snprintf(name, sizeof name, "below %d", which);
    say(name);
  }
  for (int i = 0; i < 5000; i++) { uint64_t a = number(), bits; double made = numbers(a, (int64_t)number()); memcpy(&bits, &made, 8); add(bits); }
  say("numbers");
  for (int i = 0; i < 50; i++) { uint8_t bytes[100]; size_t length = word() % 100; for (size_t j = 0; j < length; j++) bytes[j] = (uint8_t)word(); add(hash(bytes, length)); }
  say("hash");
  for (int i = 0; i < 500; i++) {
    uint64_t x[12]; int64_t out[12] = { 0 };
    size_t length = word() % 12, size = word() % 12;
    for (size_t j = 0; j < length; j++) x[j] = number();
    add(arrays(out, size, x, length, number()));
    for (size_t j = 0; j < size; j++) add((uint64_t)out[j]);
  }
  say("arrays");
  for (int i = 0; i < 500; i++) { uint64_t a = number(); uint8_t at = (uint8_t)word(); add(kept(at, a, (int64_t)number())); }
  say("kept");
  add(stops(0, 5, 6, 0)); add(stops(1, 6, 5, 0)); add(stops(2, UINT64_C(1) << 32, 0xffffffff, 0)); add(stops(3, 7, 2, 0));
  add(stops(4, 0, 0, INT64_MIN + 1)); add(stops(5, 3, 0, 0)); add(stops(6, UINT64_MAX - 1, 0, 0));
  say("stops");
  return 0;
}
