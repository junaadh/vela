#include "weather.h"

double average(const double *values, size_t count) {
  double total = 0;
  for (size_t i = 0; i < count; i++) total += values[i];
  return count ? total / count : 0;
}

double highest(const double *values, size_t count) {
  double most = count ? values[0] : 0;
  for (size_t i = 1; i < count; i++) {
    if (values[i] > most) most = values[i];
  }
  return most;
}

const char *verdict(double celsius) {
  if (celsius < 10) return "cold";
  return celsius < 22 ? "mild" : "warm";
}
