// Stands in for the Arduino core, board and libraries that the official
// repeater includes, so that its code builds unchanged on a computer.
// Nothing is stored: every file is missing.
#pragma once
#include <math.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

template <typename A, typename B> auto min(A a, B b) { return a < b ? a : b; }
template <typename A, typename B> auto max(A a, B b) { return a > b ? a : b; }

#define DEC 10
#define HEX 16
#define constrain(value, low, high) ((value) < (low) ? (low) : (value) > (high) ? (high) : (value))

uint32_t millis();
inline void delay(uint32_t) {}
// Each node has its own random numbers, so these stay unused.
inline void randomSeed(unsigned long) {}
inline long random(long low, long) { return low; }
inline char *ltoa(long value, char *text, int) { sprintf(text, "%ld", value); return text; }
inline char *itoa(int value, char *text, int) { sprintf(text, "%d", value); return text; }

class Print {
public:
  virtual ~Print() = default;
  virtual size_t write(uint8_t) { return 1; }
  virtual size_t write(const uint8_t *, size_t size) { return size; }
  virtual void flush() {}
  template <typename T> size_t print(T, int = DEC) { return 0; }
  template <typename T> size_t println(T, int = DEC) { return 0; }
  size_t println() { return 0; }
  size_t printf(const char *, ...) { return 0; }
};

class Stream : public Print {
public:
  virtual int available() { return 0; }
  virtual int read() { return -1; }
  virtual int peek() { return -1; }
  size_t readBytes(uint8_t *, size_t) { return 0; }
};
inline Stream Serial;

namespace fs {
class File : public Stream {
public:
  using Stream::read;
  int read(uint8_t *, size_t) { return 0; }
  void close() {}
  operator bool() const { return false; }
};
class FS {
public:
  bool exists(const char *) { return false; }
  bool remove(const char *) { return false; }
  bool mkdir(const char *) { return false; }
  bool format() { return false; }
  File open(const char *, const char * = "r", bool = false) { return {}; }
};
} // namespace fs
using fs::File;
inline fs::FS LittleFS;

class DateTime {
public:
  DateTime(uint32_t) {}
  int hour() const { return 0; }
  int minute() const { return 0; }
  int second() const { return 0; }
  int day() const { return 0; }
  int month() const { return 0; }
  int year() const { return 0; }
};

class CayenneLPP {
public:
  explicit CayenneLPP(size_t) {}
  void reset() {}
  uint8_t *getBuffer() { return nullptr; }
  uint8_t getSize() const { return 0; }
  void addVoltage(uint8_t, float) {}
  void addTemperature(uint8_t, float) {}
};
