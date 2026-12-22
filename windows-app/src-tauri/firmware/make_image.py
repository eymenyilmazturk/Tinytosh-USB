"""Makes tinytosh-firmware.bin, the firmware that the app carries.

Usage: make_image.py <firmware.ino.merged.bin> <firmware.ino.bin>

The Arduino IDE writes both files. The merged one is filled up to the size of the flash chip, this
keeps it only up to the end of the program.
"""
import pathlib
import sys

PROGRAM_START = 0x10000
SETTINGS = slice(0x9000, 0xE000)

if len(sys.argv) != 3:
    sys.exit(__doc__)
merged = pathlib.Path(sys.argv[1]).read_bytes()
end = PROGRAM_START + pathlib.Path(sys.argv[2]).stat().st_size
end += -end % 4

if merged[0] != 0xE9 or merged[PROGRAM_START] != 0xE9:
    sys.exit("The merged file is not an ESP32-C3 image")
if any(b != 0xFF for b in merged[SETTINGS]):
    sys.exit("The merged file has something where the settings go")

out = pathlib.Path(__file__).with_name("tinytosh-firmware.bin")
out.write_bytes(merged[:end])
print(f"{out.name}: {end} bytes")
