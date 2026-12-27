"""Zips a Linux build for a GitHub release (used by build_linux.cmd and build.sh package).

    python tools/package_linux.py <zip> <ai_terminal binary> [<version it must have>]

Python, since the program has to stay marked as executable, which Windows' tar can't do.
"""

import os
import sys
import zipfile

out, exe = sys.argv[1:3]
version = sys.argv[3] if len(sys.argv) > 3 else ""
assets = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets")

with open(exe, "rb") as f:
    program = f.read()
if not program.startswith(b"\x7fELF"):
    sys.exit(f"{exe} isn't a Linux program.")
# With another version than its release's, the app would offer the same update forever.
if version.encode() not in program:
    sys.exit(f"{exe} doesn't have version {version}.")

files = [("ai_terminal", program, 0o755)]
for src, name in [("ai_terminal.desktop", "ai_terminal.desktop"), ("icon_256.png", "ai_terminal.png")]:
    with open(os.path.join(assets, src), "rb") as f:
        files.append((name, f.read(), 0o644))

with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for name, data, mode in files:
        info = zipfile.ZipInfo(name)
        info.create_system = 3  # Unix: the permissions below count
        info.external_attr = (0o100000 | mode) << 16
        info.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(info, data)
