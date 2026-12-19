// The official firmware's filesystem for nRF boards, in memory, with the
// settings from its InternalFileSystem.cpp.
#include "lfs.h"
#include <stdlib.h>
#include <string.h>

// FreeRTOS has these on the board.
void *pvPortMalloc(size_t size) { return malloc(size); }
void vPortFree(void *memory) { free(memory); }

enum { BLOCK = 128, BLOCKS = 7 * 4096 / BLOCK };

static int flash_read(const struct lfs_config *c, lfs_block_t block, lfs_off_t off, void *data, lfs_size_t len) {
  memcpy(data, (uint8_t *)c->context + block * BLOCK + off, len);
  return 0;
}

static int flash_prog(const struct lfs_config *c, lfs_block_t block, lfs_off_t off, const void *data, lfs_size_t len) {
  memcpy((uint8_t *)c->context + block * BLOCK + off, data, len);
  return 0;
}

static int flash_erase(const struct lfs_config *c, lfs_block_t block) { return 0; }
static int flash_sync(const struct lfs_config *c) { return 0; }

// Writes a file to the 28 KiB in `disk`, after removing the old one as the
// official firmware does. Formats the disk if it has no filesystem.
int littlefs1_write(uint8_t *disk, const char *path, const uint8_t *data, size_t len) {
  struct lfs_config config = {
      .context = disk,
      .read = flash_read,
      .prog = flash_prog,
      .erase = flash_erase,
      .sync = flash_sync,
      .read_size = BLOCK,
      .prog_size = BLOCK,
      .block_size = BLOCK,
      .block_count = BLOCKS,
      .lookahead = 128,
  };
  lfs_t lfs;
  if (lfs_mount(&lfs, &config)) {
    memset(disk, 0xff, BLOCKS * BLOCK);
    if (lfs_format(&lfs, &config) || lfs_mount(&lfs, &config)) return -1;
  }
  lfs_remove(&lfs, path);
  lfs_file_t file;
  int error = lfs_file_open(&lfs, &file, path, LFS_O_WRONLY | LFS_O_CREAT);
  if (!error) {
    error = lfs_file_write(&lfs, &file, data, len) != (lfs_ssize_t)len;
    error |= lfs_file_close(&lfs, &file) != 0;
  }
  lfs_unmount(&lfs);
  return error;
}
