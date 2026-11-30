#!/usr/bin/env python3
"""Materialize the deterministic Issue #4968 kerning smoke faces.

`RHWPExactKerningSmoke.ttf` carries the pairs only in GPOS. Hancom 12.30 reads
only the legacy `kern` table, so `RHWPExactLegacyKerningSmoke.ttf` carries the
same pairs (`A V -80`, `T o -40`) only in a legacy format 0 `kern` table.
"""

from __future__ import annotations

import hashlib
import sys
from pathlib import Path

from font_kerning_boundary import synthetic_font


ROOT = Path(__file__).resolve().parents[1]
FONTS = ROOT / "tests" / "fixtures" / "fonts"
FIXTURES = (
    (
        "RHWPExactKerningSmoke.ttf",
        "775667d1980cd734e331f01e9390e02191bc35d669325291c842968cb0a4a9fc",
        lambda: synthetic_font(gpos=True, legacy=False),
    ),
    (
        "RHWPExactLegacyKerningSmoke.ttf",
        "3eadc75743066f7f85e3dcbfc29e5ef8e5e951ab6b913a7d31f3482280ee33f0",
        lambda: synthetic_font(
            gpos=False,
            legacy=True,
            legacy_pairs={("A", "V"): -80, ("T", "o"): -40},
        ),
    ),
)


def main() -> int:
    for name, expected, build in FIXTURES:
        data = build()
        digest = hashlib.sha256(data).hexdigest()
        if digest != expected:
            raise RuntimeError(f"{name} drift: {digest}")
        output = FONTS / name
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(data)
        print(f"{output.relative_to(ROOT)} {len(data)} {digest}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
