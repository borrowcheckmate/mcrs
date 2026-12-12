// The filesystem of the official firmware for ESP32 boards, in memory, written
// to as ESP-IDF 4.4 does for it.
#include "spiffs.h"
#include "spiffs_nucleus.h"
#include <string.h>

enum { BLOCK = 4096, PAGE = 256, FILES = 4, CHUNK = 40 };

struct disk {
  uint8_t *bytes;
  // The writes and erases before the power fails, or -1.
  int changes_left;
  int cut;
};

// How many bytes of this change still happen: half of the one during which the
// power fails, and none after it.
static uint32_t powered(struct disk *disk, uint32_t len) {
  if (disk->cut) return 0;
  if (disk->changes_left == 0) {
    disk->cut = 1;
    return len / 2;
  }
  if (disk->changes_left > 0) disk->changes_left--;
  return len;
}

static s32_t flash_read(spiffs *fs, u32_t at, u32_t len, u8_t *out) {
  memcpy(out, ((struct disk *)fs->user_data)->bytes + at, len);
  return SPIFFS_OK;
}

static s32_t flash_write(spiffs *fs, u32_t at, u32_t len, u8_t *data) {
  struct disk *disk = fs->user_data;
  uint32_t done = powered(disk, len);
  for (uint32_t i = 0; i < done; i++) disk->bytes[at + i] &= data[i];
  return disk->cut ? -1 : SPIFFS_OK;
}

static s32_t flash_erase(spiffs *fs, u32_t at, u32_t len) {
  struct disk *disk = fs->user_data;
  memset(disk->bytes + at, 0xff, powered(disk, len));
  return disk->cut ? -1 : SPIFFS_OK;
}

// Replaces a file in the `len` bytes at `bytes`, or removes it without `data`.
// Formats them if they have no filesystem. Returns 1 if the power failed after
// `changes` writes and erases, and a negative number on another error.
int spiffs_put(uint8_t *bytes, uint32_t len, const char *path, const uint8_t *data, size_t size, int changes) {
  struct disk disk = {bytes, -1, 0};
  spiffs fs = {0};
  fs.user_data = &disk;
  spiffs_config config = {
      .hal_read_f = flash_read,
      .hal_write_f = flash_write,
      .hal_erase_f = flash_erase,
      .phys_size = len,
      .phys_addr = 0,
      .phys_erase_block = BLOCK,
      .log_block_size = BLOCK,
      .log_page_size = PAGE,
  };
  static _Thread_local uint8_t work[PAGE * 2], files[FILES * sizeof(spiffs_fd)], cache[FILES * (PAGE + 32) + 64];
#define MOUNT SPIFFS_mount(&fs, &config, work, files, sizeof(files), cache, sizeof(cache), 0)
  if (MOUNT != SPIFFS_OK) {
    SPIFFS_unmount(&fs);
    if (SPIFFS_format(&fs) != SPIFFS_OK || MOUNT != SPIFFS_OK) return -1;
  }
  disk.changes_left = changes;

  int result = 0;
  if (!data) {
    result = SPIFFS_remove(&fs, path);
  } else {
    spiffs_file file = SPIFFS_open(&fs, path, SPIFFS_CREAT | SPIFFS_TRUNC | SPIFFS_WRONLY, 0);
    if (file < 0) {
      result = file;
    } else {
      // ESP-IDF sets the time of change first.
      uint32_t time = 0x12345678;
      result = SPIFFS_fupdate_meta(&fs, file, &time);
      for (size_t at = 0; at < size && result >= 0; at += CHUNK) {
        size_t part = size - at < CHUNK ? size - at : CHUNK;
        result = SPIFFS_write(&fs, file, (void *)(data + at), part);
      }
      if (result >= 0) result = SPIFFS_close(&fs, file);
    }
  }
  SPIFFS_unmount(&fs);
  return disk.cut ? 1 : result < 0 ? -1 : 0;
}
