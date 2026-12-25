#!/usr/bin/env python3
"""Regenerate all platform icon assets from icon.svg (requires Inkscape)."""

from pathlib import Path
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
PNGS = {
    "32x32.png": 32, "64x64.png": 64, "128x128.png": 128,
    "128x128@2x.png": 256, "icon.png": 512, "StoreLogo.png": 50,
    **{f"Square{n}x{n}Logo.png": n for n in (30, 44, 71, 89, 107, 142, 150, 284, 310)},
}
ICO = (16, 24, 32, 48, 64, 128, 256)
ICNS = {
    b"icp4": 16, b"icp5": 32, b"icp6": 64, b"ic07": 128,
    b"ic08": 256, b"ic09": 512, b"ic10": 1024, b"ic11": 32,
    b"ic12": 64, b"ic13": 256, b"ic14": 512,
}


def rasterize(directory: Path, size: int) -> bytes:
    output = directory / f"{size}.png"
    subprocess.run(
        ["inkscape", str(ROOT / "icon.svg"), f"--export-filename={output}",
         f"--export-width={size}", f"--export-height={size}",
         "--export-background-opacity=0"],
        check=True,
    )
    png = output.read_bytes()
    if png[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack(">IIBB", png[16:26]) != (size, size, 8, 6):
        raise ValueError(f"Expected RGBA PNG of {size}×{size}")
    return png


def windows_icon(rasters: dict[int, bytes]) -> bytes:
    offset = 6 + 16 * len(ICO)
    entries = []
    for size in ICO:
        png = rasters[size]
        # ICO uses 0 to represent 256 in its one-byte width and height.
        field = size % 256
        entries.append(struct.pack("<BBBBHHII", field, field, 0, 0, 1, 32, len(png), offset))
        offset += len(png)
    return struct.pack("<HHH", 0, 1, len(ICO)) + b"".join(entries) + b"".join(rasters[n] for n in ICO)


def mac_icon(rasters: dict[int, bytes]) -> bytes:
    frames = b"".join(
        kind + struct.pack(">I", 8 + len(rasters[size])) + rasters[size]
        for kind, size in ICNS.items()
    )
    return b"icns" + struct.pack(">I", 8 + len(frames)) + frames


def main() -> None:
    with tempfile.TemporaryDirectory() as work:
        sizes = set(PNGS.values()) | set(ICO) | set(ICNS.values())
        rasters = {n: rasterize(Path(work), n) for n in sorted(sizes)}
    for name, size in PNGS.items():
        (ROOT / name).write_bytes(rasters[size])
    (ROOT / "icon.ico").write_bytes(windows_icon(rasters))
    (ROOT / "icon.icns").write_bytes(mac_icon(rasters))


if __name__ == "__main__":
    main()
