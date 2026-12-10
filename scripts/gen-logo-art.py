#!/usr/bin/env python3
"""Convert resources/branding/banyux-logo.png into truecolor half-block terminal art.

Output: crates/terminal-core/src/banyux_logo.ans (embedded via include_str!).
Each text cell encodes two vertically stacked pixels using U+2580/U+2584 and
24-bit SGR color, so the logo keeps both blues of the BANYUX mark.
Re-run after changing the logo:  python3 scripts/gen-logo-art.py [--width 36]
"""
import argparse
import pathlib

import numpy as np
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
SRC = ROOT / "resources/branding/banyux-logo.png"
DST = ROOT / "crates/terminal-core/src/banyux_logo.ans"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--width", type=int, default=36, help="logo width in terminal columns")
    args = ap.parse_args()

    rgba = np.asarray(Image.open(SRC).convert("RGBA")).astype(np.float32)
    img = rgba[..., :3]
    # The logo has a transparent background; fall back to near-white keying for flat images.
    if rgba[..., 3].min() < 255:
        mask = (rgba[..., 3] > 127).astype(np.float32)
    else:
        mask = (img.min(axis=2) < 235).astype(np.float32)
    ys, xs = np.where(mask > 0)
    y0, y1, x0, x1 = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
    img, mask = img[y0:y1, x0:x1], mask[y0:y1, x0:x1]

    w = args.width
    h = int(round(w * (y1 - y0) / (x1 - x0)))
    h += h % 2  # two pixels per text row

    premul = (img * mask[..., None]).astype(np.uint8)
    m_small = np.asarray(Image.fromarray((mask * 255).astype(np.uint8)).resize((w, h), Image.BOX)).astype(np.float32) / 255
    c_small = np.stack(
        [
            np.asarray(Image.fromarray(premul[..., i]).resize((w, h), Image.BOX)).astype(np.float32)
            for i in range(3)
        ],
        axis=2,
    )
    c_small = np.where(m_small[..., None] > 0, c_small / np.maximum(m_small[..., None], 1e-3), 0)
    opaque = m_small >= 0.5

    rows = []
    for ry in range(0, h, 2):
        line = []
        for x in range(w):
            top_on, bot_on = opaque[ry, x], opaque[ry + 1, x]
            tc = c_small[ry, x].clip(0, 255).astype(int)
            bc = c_small[ry + 1, x].clip(0, 255).astype(int)
            if top_on and bot_on and int(np.abs(tc - bc).max()) < 24:
                # Near-identical halves: a solid block keeps the shape intact even without color.
                mc = ((tc + bc) // 2).tolist()
                line.append(f"\x1b[0m\x1b[38;2;{mc[0]};{mc[1]};{mc[2]}m\u2588")
            elif top_on and bot_on:
                line.append(f"\x1b[38;2;{tc[0]};{tc[1]};{tc[2]};48;2;{bc[0]};{bc[1]};{bc[2]}m\u2580")
            elif top_on:
                line.append(f"\x1b[0m\x1b[38;2;{tc[0]};{tc[1]};{tc[2]}m\u2580")
            elif bot_on:
                line.append(f"\x1b[0m\x1b[38;2;{bc[0]};{bc[1]};{bc[2]}m\u2584")
            else:
                line.append("\x1b[0m ")
        rows.append("".join(line) + "\x1b[0m")
    DST.write_text("\n".join(rows) + "\n", encoding="utf-8")
    print(f"wrote {DST} ({w} cols x {len(rows)} rows)")


if __name__ == "__main__":
    main()
