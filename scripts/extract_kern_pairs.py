#!/usr/bin/env python3
"""글꼴의 옛 `kern` 표(format 0, 가로)에서 한컴이 쓰는 글자 쌍 간격만 뽑는다.

한컴 12.30 Mac은 옛 `kern` 표만 읽고 GPOS는 읽지 않는다. 라틴 글에 쓰는
U+0020..U+024F(공백·라틴 문자·기호)와 U+2010..U+206F(따옴표·대시 등 일반 구두점)
글자 쌍만 남긴다. 한컴은 공백 뒤 글자와의 쌍(` A`)은 당기지 않고 글자 뒤 공백과의
쌍(`V `)은 당기므로, 왼쪽이 공백인 쌍만 뺀다. 결과는 엔진이
`include_bytes!`로 싣는 정렬된 6바이트 레코드다: 왼쪽 글자 u16, 오른쪽 글자 u16,
간격 i16(글꼴 단위), 모두 big-endian. 글꼴 파일은 저장소에 넣지 않는다.

사용: python3 scripts/extract_kern_pairs.py <글꼴.ttf> <출력.bin>
첫 줄에 unitsPerEm과 쌍 수를 출력한다.

src/renderer/kerning_pairs/의 원본(한컴 12.30 Mac이 그리는 글꼴 파일):
  arial.bin, times.bin, malgun.bin, hcr-batang.bin, hcr-dotum.bin
    Hancom Office HWP.app/Contents/Resources/Hnc/Shared/TTF/Install/
    arial.ttf, times.ttf, malgun.ttf, HANBatang.ttf, HANDotum.ttf
  arial-italic.bin, times-italic.bin
    /System/Library/Fonts/Supplemental/Arial Italic.ttf, Times New Roman Italic.ttf
"""

import struct
import sys

RANGES = ((0x20, 0x24F), (0x2010, 0x206F))


def tables(data):
    count = struct.unpack_from(">H", data, 4)[0]
    out = {}
    for i in range(count):
        tag, _, offset, length = struct.unpack_from(">4sIII", data, 12 + 16 * i)
        out[tag.decode("latin-1")] = data[offset : offset + length]
    return out


def cmap_chars(cmap):
    """글리프 번호 → 그 글리프로 가는 범위 안 글자 목록."""
    glyph_chars = {}
    count = struct.unpack_from(">H", cmap, 2)[0]
    best = None
    for i in range(count):
        platform, encoding, offset = struct.unpack_from(">HHI", cmap, 4 + 8 * i)
        if (platform, encoding) in ((3, 1), (0, 3), (3, 10), (0, 4)):
            fmt = struct.unpack_from(">H", cmap, offset)[0]
            if fmt == 4 and best is None:
                best = offset
    if best is None:
        raise SystemExit("cmap format 4 없음")
    seg_x2 = struct.unpack_from(">H", cmap, best + 6)[0]
    seg = seg_x2 // 2
    ends = best + 14
    starts = ends + seg_x2 + 2
    deltas = starts + seg_x2
    ranges = deltas + seg_x2
    for s in range(seg):
        end = struct.unpack_from(">H", cmap, ends + 2 * s)[0]
        start = struct.unpack_from(">H", cmap, starts + 2 * s)[0]
        delta = struct.unpack_from(">h", cmap, deltas + 2 * s)[0]
        range_offset = struct.unpack_from(">H", cmap, ranges + 2 * s)[0]
        codes = (c for low, high in RANGES for c in range(max(start, low), min(end, high) + 1))
        for code in codes:
            if code == 0xA0 or code == 0x202F or code == 0x205F:
                continue
            if range_offset == 0:
                glyph = (code + delta) & 0xFFFF
            else:
                at = ranges + 2 * s + range_offset + 2 * (code - start)
                glyph = struct.unpack_from(">H", cmap, at)[0]
                if glyph:
                    glyph = (glyph + delta) & 0xFFFF
            if glyph:
                glyph_chars.setdefault(glyph, []).append(code)
    return glyph_chars


def kern_pairs(kern):
    """가로·비교차·format 0 하위 표의 (왼 글리프, 오른 글리프) → 값 합."""
    version = struct.unpack_from(">H", kern, 0)[0]
    if version != 0:
        raise SystemExit("Apple kern 표는 다루지 않는다")
    count = struct.unpack_from(">H", kern, 2)[0]
    pairs = {}
    at = 4
    for _ in range(count):
        _, length, coverage = struct.unpack_from(">HHH", kern, at)
        fmt = coverage >> 8
        horizontal = coverage & 1
        minimum = coverage & 2
        cross = coverage & 4
        if fmt == 0 and horizontal and not minimum and not cross:
            n = struct.unpack_from(">H", kern, at + 6)[0]
            for i in range(n):
                left, right, value = struct.unpack_from(">HHh", kern, at + 14 + 6 * i)
                pairs[(left, right)] = pairs.get((left, right), 0) + value
        at += length
    return pairs


def main():
    font_path, out_path = sys.argv[1], sys.argv[2]
    data = open(font_path, "rb").read()
    t = tables(data)
    units_per_em = struct.unpack_from(">H", t["head"], 18)[0]
    glyph_chars = cmap_chars(t["cmap"])
    records = {}
    for (left, right), value in kern_pairs(t["kern"]).items():
        if value == 0:
            continue
        for lc in glyph_chars.get(left, ()):
            if lc == 0x20:
                continue
            for rc in glyph_chars.get(right, ()):
                records[(lc, rc)] = value
    with open(out_path, "wb") as out:
        for (lc, rc), value in sorted(records.items()):
            out.write(struct.pack(">HHh", lc, rc, value))
    print(units_per_em, len(records))


if __name__ == "__main__":
    main()
