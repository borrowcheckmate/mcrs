// The simulated board and radio that the official repeater is built for.
#pragma once
#include <Mesh.h>
#include <helpers/SensorManager.h>

struct SimBoard : mesh::MainBoard {
  uint16_t getBattMilliVolts() override { return 4000; }
  const char *getManufacturerName() const override { return "simulator"; }
  void reboot() override { abort(); }
  uint8_t getStartupReason() const override { return BD_STARTUP_NORMAL; }
  template <typename T> void attachDynamicPrefs(T) {}
};

// Only used for settings and statistics; packets go through each node's own radio.
struct SimRadioDriver {
  void setParams(float, float, uint8_t, uint8_t) {}
  void setTxPower(int8_t) {}
  bool setRxBoostedGainMode(bool) { return true; }
  bool getRxBoostedGainMode() { return true; }
  float getLastRSSI() { return -90; }
  float getLastSNR() { return 5; }
  uint32_t getPacketsRecv() { return 0; }
  uint32_t getPacketsSent() { return 0; }
  uint32_t getPacketsRecvErrors() { return 0; }
  void resetStats() {}
};

struct SimRtc : mesh::RTCClock {
  uint32_t getCurrentTime() override { return millis() / 1000; }
  void setCurrentTime(uint32_t) override {}
};

extern SimBoard board;
extern SimRtc rtc_clock;
extern SimRadioDriver radio_driver;
extern SensorManager sensors;
