.PHONY: heltec-v3-build heltec-v3-run heltec-v3-flash heltec-v3-bins heltec-v3-full-bin heltec-v3-upgrade-bin heltec-v4-build heltec-v4-run heltec-v4-flash heltec-v4-bins heltec-v4-full-bin heltec-v4-upgrade-bin heltec-wsl3-build heltec-wsl3-run heltec-wsl3-flash heltec-wsl3-bins heltec-wsl3-full-bin heltec-wsl3-upgrade-bin clean-dist print-version

HELTEC_PARTITIONS := partitions.csv
HELTEC_V3_CHIP := esp32s3
HELTEC_V3_FLASH_SIZE := 8mb
HELTEC_V3_FLASH_MODE := dio
HELTEC_V3_FLASH_FREQ := 40mhz
HELTEC_V3_ELF := target/xtensa-esp32s3-none-elf/release/terp-heltec_v3
HELTEC_V4_CHIP := esp32s3
HELTEC_V4_FLASH_SIZE := 16mb
HELTEC_V4_FLASH_MODE := dio
HELTEC_V4_FLASH_FREQ := 40mhz
HELTEC_V4_ELF := target/xtensa-esp32s3-none-elf/release/terp-heltec_v4
HELTEC_WSL3_CHIP := esp32s3
HELTEC_WSL3_FLASH_SIZE := 8mb
HELTEC_WSL3_FLASH_MODE := dio
HELTEC_WSL3_FLASH_FREQ := 40mhz
HELTEC_WSL3_ELF := target/xtensa-esp32s3-none-elf/release/terp-heltec_wsl3
DIST_DIR := dist
ARM_OBJCOPY ?= arm-none-eabi-objcopy

# One optional profile file, applied after defaults.conf.
# Bare filenames are resolved in profiles/; paths are relative to the workspace.
PROFILE ?=
# Cargo reserves PROFILE for debug/release.
export TERP_PROFILE := $(PROFILE)
ifneq ($(strip $(PROFILE)),)
empty :=
space := $(empty) $(empty)
PROFILE_SUFFIX := -$(basename $(notdir $(subst $(space),_,$(PROFILE))))
endif
# Command-line VERSION overrides this for reproducible packaging in CI.
VERSION := $(shell git describe --tags --dirty --always --abbrev=8 --match 'v[0-9]*' 2>/dev/null | tr '/' '-')
ifeq ($(strip $(VERSION)),)
VERSION := unknown
endif

heltec-v3-build:
	cd crates/terp-esp32 && cargo +esp build --release --bin terp-heltec_v3

NRF_BOARDS := rak4631 solar-p1 xiao-nrf52840 heltec-t096
.PHONY: $(addsuffix -build,$(NRF_BOARDS)) $(addsuffix -uf2,$(NRF_BOARDS))

$(addsuffix -build,$(NRF_BOARDS)): %-build:
	cd crates/terp-nrf52840 && cargo build --release --locked --bin terp-$*

rak4631-uf2 heltec-t096-uf2: UF2_BASE := 0x26000
solar-p1-uf2 xiao-nrf52840-uf2: UF2_BASE := 0x27000

$(addsuffix -uf2,$(NRF_BOARDS)): %-uf2: %-build | $(DIST_DIR)
	$(ARM_OBJCOPY) -O binary crates/terp-nrf52840/target/thumbv7em-none-eabi/release/terp-$* $(DIST_DIR)/terp-$*.bin
	python3 tools/nrf-uf2.py --base $(UF2_BASE) $(DIST_DIR)/terp-$*.bin $(DIST_DIR)/terp-$*$(PROFILE_SUFFIX)-$(VERSION).uf2

heltec-v3-run heltec-v3-flash:
	cd crates/terp-esp32 && cargo +esp run --release --bin terp-heltec_v3

heltec-v3-bins: heltec-v3-full-bin heltec-v3-upgrade-bin

heltec-v3-full-bin: heltec-v3-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_V3_CHIP) \
		--flash-size $(HELTEC_V3_FLASH_SIZE) \
		--flash-mode $(HELTEC_V3_FLASH_MODE) \
		--flash-freq $(HELTEC_V3_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--merge --skip-padding \
		$(HELTEC_V3_ELF) \
		../../$(DIST_DIR)/terp-heltec-v3$(PROFILE_SUFFIX)-$(VERSION)-merged.bin

heltec-v3-upgrade-bin: heltec-v3-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_V3_CHIP) \
		--flash-size $(HELTEC_V3_FLASH_SIZE) \
		--flash-mode $(HELTEC_V3_FLASH_MODE) \
		--flash-freq $(HELTEC_V3_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--target-app-partition ota_0 \
		$(HELTEC_V3_ELF) \
		../../$(DIST_DIR)/terp-heltec-v3$(PROFILE_SUFFIX)-$(VERSION)-upgrade.bin

heltec-v4-build:
	cd crates/terp-esp32 && cargo +esp build --release --bin terp-heltec_v4

heltec-v4-run heltec-v4-flash:
	cd crates/terp-esp32 && cargo +esp run --release --bin terp-heltec_v4

heltec-v4-bins: heltec-v4-full-bin heltec-v4-upgrade-bin

heltec-v4-full-bin: heltec-v4-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_V4_CHIP) \
		--flash-size $(HELTEC_V4_FLASH_SIZE) \
		--flash-mode $(HELTEC_V4_FLASH_MODE) \
		--flash-freq $(HELTEC_V4_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--merge --skip-padding \
		$(HELTEC_V4_ELF) \
		../../$(DIST_DIR)/terp-heltec-v4$(PROFILE_SUFFIX)-$(VERSION)-merged.bin

heltec-v4-upgrade-bin: heltec-v4-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_V4_CHIP) \
		--flash-size $(HELTEC_V4_FLASH_SIZE) \
		--flash-mode $(HELTEC_V4_FLASH_MODE) \
		--flash-freq $(HELTEC_V4_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--target-app-partition ota_0 \
		$(HELTEC_V4_ELF) \
		../../$(DIST_DIR)/terp-heltec-v4$(PROFILE_SUFFIX)-$(VERSION)-upgrade.bin

heltec-wsl3-build:
	cd crates/terp-esp32 && cargo +esp build --release --bin terp-heltec_wsl3

heltec-wsl3-run heltec-wsl3-flash:
	cd crates/terp-esp32 && cargo +esp run --release --bin terp-heltec_wsl3

heltec-wsl3-bins: heltec-wsl3-full-bin heltec-wsl3-upgrade-bin

heltec-wsl3-full-bin: heltec-wsl3-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_WSL3_CHIP) \
		--flash-size $(HELTEC_WSL3_FLASH_SIZE) \
		--flash-mode $(HELTEC_WSL3_FLASH_MODE) \
		--flash-freq $(HELTEC_WSL3_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--merge --skip-padding \
		$(HELTEC_WSL3_ELF) \
		../../$(DIST_DIR)/terp-heltec-wsl3$(PROFILE_SUFFIX)-$(VERSION)-merged.bin

heltec-wsl3-upgrade-bin: heltec-wsl3-build | $(DIST_DIR)
	cd crates/terp-esp32 && espflash save-image \
		--chip $(HELTEC_WSL3_CHIP) \
		--flash-size $(HELTEC_WSL3_FLASH_SIZE) \
		--flash-mode $(HELTEC_WSL3_FLASH_MODE) \
		--flash-freq $(HELTEC_WSL3_FLASH_FREQ) \
		--partition-table $(HELTEC_PARTITIONS) \
		--target-app-partition ota_0 \
		$(HELTEC_WSL3_ELF) \
		../../$(DIST_DIR)/terp-heltec-wsl3$(PROFILE_SUFFIX)-$(VERSION)-upgrade.bin

$(DIST_DIR):
	mkdir -p $(DIST_DIR)

clean-dist:
	rm -rf $(DIST_DIR)

print-version:
	@printf '%s\n' '$(VERSION)'
