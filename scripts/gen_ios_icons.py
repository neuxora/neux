#!/usr/bin/env python3
"""Generate 21 Apple iOS 26 / macOS Tahoe Liquid Glass squircle PNG icons.

Renders each icon at 4x supersampling (512x512 RGBA) and downsamples with
Image.LANCZOS to 128x128 RGBA transparent PNGs in:
    crates/neux-dock/assets/icons/<name>.png

Requires: Pillow (PIL).
"""

from __future__ import annotations

import math
import os
from pathlib import Path
from typing import Callable, List, Sequence, Tuple

from PIL import Image, ImageChops, ImageDraw, ImageFilter

SIZE = 512
OUT_SIZE = 128
MARGIN = 24  # 6px at 128x128 so the squircle never clips
SQUIRCLE_N = 4.6

Color = Tuple[int, int, int]
ColorA = Tuple[int, int, int, int]


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def lerp_color(c0: Color, c1: Color, t: float) -> Color:
    t = max(0.0, min(1.0, t))
    return (
        int(round(lerp(c0[0], c1[0], t))),
        int(round(lerp(c0[1], c1[1], t))),
        int(round(lerp(c0[2], c1[2], t))),
    )


def sample_stops(stops: Sequence[Tuple[float, Color]], t: float) -> Color:
    t = max(0.0, min(1.0, t))
    if t <= stops[0][0]:
        return stops[0][1]
    for i in range(len(stops) - 1):
        t0, c0 = stops[i]
        t1, c1 = stops[i + 1]
        if t <= t1:
            span = max(1e-6, t1 - t0)
            return lerp_color(c0, c1, (t - t0) / span)
    return stops[-1][1]


def build_squircle_mask(
    size: int = SIZE, margin: int = MARGIN, n: float = SQUIRCLE_N
) -> Image.Image:
    """Continuous Apple superellipse squircle mask (n=4.6) with smooth AA edge."""
    half = size * 0.5
    radius = half - margin
    inv_r = 1.0 / radius
    inv_n = 1.0 / n
    aa_px = 2.0

    # Precompute |x/R|^n for each coordinate to keep pure-Python generation fast.
    ax = [abs((x + 0.5 - half) * inv_r) ** n for x in range(size)]
    data = bytearray(size * size)
    idx = 0
    for y in range(size):
        yn = ax[y]
        for x in range(size):
            d = (ax[x] + yn) ** inv_n
            # Signed distance in approximate pixels from boundary (d = 1.0)
            cov = (1.0 - d) * radius / aa_px + 0.5
            if cov <= 0.0:
                val = 0
            elif cov >= 1.0:
                val = 255
            else:
                # Smoothstep for extra optical smoothness
                cov = cov * cov * (3.0 - 2.0 * cov)
                val = int(round(cov * 255.0))
            data[idx] = val
            idx += 1
    return Image.frombytes("L", (size, size), bytes(data))


def build_mini_squircle_mask(size: int, n: float = 4.4) -> Image.Image:
    return build_squircle_mask(size=size, margin=max(2, size // 24), n=n)


def make_gradient(
    stops: Sequence[Tuple[float, Color]],
    angle_deg: float = 90.0,
    size: int = SIZE,
) -> Image.Image:
    """Create a smooth multi-stop linear gradient (angle_deg=90 is top-to-bottom)."""
    # Compute at 128x128 and upscale bicubically for silky-smooth zero-banding output.
    grid = 128
    rad = math.radians(angle_deg)
    dx = math.cos(rad)
    dy = math.sin(rad)
    # Normalize projection to [0, 1] across the unit square.
    corners = [
        (-0.5 * dx - 0.5 * dy),
        (0.5 * dx - 0.5 * dy),
        (-0.5 * dx + 0.5 * dy),
        (0.5 * dx + 0.5 * dy),
    ]
    lo, hi = min(corners), max(corners)
    inv_span = 1.0 / max(1e-6, hi - lo)

    buf = bytearray(grid * grid * 4)
    idx = 0
    for y in range(grid):
        ny = (y + 0.5) / grid - 0.5
        for x in range(grid):
            nx = (x + 0.5) / grid - 0.5
            t = ((nx * dx + ny * dy) - lo) * inv_span
            r, g, b = sample_stops(stops, t)
            buf[idx] = r
            buf[idx + 1] = g
            buf[idx + 2] = b
            buf[idx + 3] = 255
            idx += 4
    small = Image.frombytes("RGBA", (grid, grid), bytes(buf))
    return small.resize((size, size), Image.BICUBIC)


def add_radial_glow(
    img: Image.Image,
    center: Tuple[float, float],
    radius: float,
    color: Color,
    peak_alpha: int,
) -> Image.Image:
    """Overlay a soft radial glow (used for iOS 26 vibrancy depth & speculars)."""
    grid = 128
    scale = grid / float(SIZE)
    cx = center[0] * scale
    cy = center[1] * scale
    r = max(1.0, radius * scale)
    inv_r = 1.0 / r
    cr, cg, cb = color

    buf = bytearray(grid * grid * 4)
    idx = 0
    for y in range(grid):
        dy = (y + 0.5 - cy) * inv_r
        dy2 = dy * dy
        for x in range(grid):
            dx = (x + 0.5 - cx) * inv_r
            d2 = dx * dx + dy2
            if d2 < 1.0:
                falloff = 1.0 - math.sqrt(d2)
                a = int(round((falloff * falloff) * peak_alpha))
            else:
                a = 0
            buf[idx] = cr
            buf[idx + 1] = cg
            buf[idx + 2] = cb
            buf[idx + 3] = a
            idx += 4
    glow = Image.frombytes("RGBA", (grid, grid), bytes(buf)).resize(
        (SIZE, SIZE), Image.BICUBIC
    )
    return Image.alpha_composite(img, glow)


class SquircleFinish:
    """Precomputed iOS 26 / macOS Tahoe Liquid Glass squircle masks & highlights."""

    def __init__(self) -> None:
        self.mask = build_squircle_mask(SIZE, MARGIN, SQUIRCLE_N)
        self.inner_mask = build_squircle_mask(SIZE, MARGIN + 5, SQUIRCLE_N)
        self.inner_mask_wide = build_squircle_mask(SIZE, MARGIN + 10, SQUIRCLE_N)

        # Crisp 1.5px-equivalent (6px @ 512) rim ring: mask - inner_mask.
        rim_ring = ImageChops.subtract(self.mask, self.inner_mask)

        # Top rim weight (strong across top, fading along sides).
        top_fade = Image.new("L", (SIZE, SIZE), 0)
        d = ImageDraw.Draw(top_fade)
        for y in range(SIZE):
            t = max(0.0, min(1.0, (y - MARGIN) / float(SIZE - 2 * MARGIN)))
            w = max(0.0, (1.0 - t * 1.45)) ** 1.35
            v = int(round(w * 255))
            if v > 0:
                d.line([(0, y), (SIZE, y)], fill=v)
        self.top_rim_alpha = ImageChops.multiply(rim_ring, top_fade)

        # Bottom inner bounce (soft curved inner highlight near bottom edge).
        bounce_ring = ImageChops.subtract(self.mask, self.inner_mask_wide).filter(
            ImageFilter.GaussianBlur(radius=4)
        )
        bot_fade = Image.new("L", (SIZE, SIZE), 0)
        db = ImageDraw.Draw(bot_fade)
        for y in range(SIZE):
            t = max(0.0, min(1.0, (y - MARGIN) / float(SIZE - 2 * MARGIN)))
            w = max(0.0, (t - 0.58) / 0.42) ** 1.6
            v = int(round(w * 255))
            if v > 0:
                db.line([(0, y), (SIZE, y)], fill=v)
        self.bottom_bounce_alpha = ImageChops.multiply(
            ImageChops.multiply(bounce_ring, bot_fade), self.mask
        )

        # Curved top glass specular reflection arc.
        spec = Image.new("L", (SIZE, SIZE), 0)
        ds = ImageDraw.Draw(spec)
        # Wide shallow ellipse centered above the icon top to produce a smooth convex arc.
        ds.ellipse([-96, -240, SIZE + 96, 232], fill=255)
        spec = spec.filter(ImageFilter.GaussianBlur(radius=18))
        # Fade gently from top downward so it reads like optical curved glass.
        spec_grad = Image.new("L", (SIZE, SIZE), 0)
        dg = ImageDraw.Draw(spec_grad)
        for y in range(SIZE):
            t = max(0.0, min(1.0, (y - MARGIN) / 220.0))
            v = int(round(max(0.0, (1.0 - t) ** 1.25) * 255))
            if v > 0:
                dg.line([(0, y), (SIZE, y)], fill=v)
        self.specular_alpha = ImageChops.multiply(
            ImageChops.multiply(spec, spec_grad), self.mask
        )

        # Subtle outer rim dark bevel (inside bottom edge) for depth.
        self.outer_bevel_alpha = ImageChops.multiply(rim_ring, bot_fade)

    def make_base(
        self,
        stops: Sequence[Tuple[float, Color]],
        angle_deg: float = 115.0,
        top_rim_opacity: float = 0.58,
        specular_opacity: float = 0.24,
        bounce_opacity: float = 0.22,
        bounce_color: Color = (255, 255, 255),
        extra_glows: Sequence[Tuple[Tuple[float, float], float, Color, int]] = (),
    ) -> Image.Image:
        """Render the glossy iOS 26 squircle base before compositing the glyph."""
        bg = make_gradient(stops, angle_deg=angle_deg, size=SIZE)
        for center, rad, col, alpha in extra_glows:
            bg = add_radial_glow(bg, center, rad, col, alpha)

        # Apply curved top glass specular reflection arc.
        if specular_opacity > 0.0:
            spec_layer = Image.new("RGBA", (SIZE, SIZE), (255, 255, 255, 0))
            spec_a = self.specular_alpha.point(
                lambda p: int(round(p * specular_opacity))
            )
            spec_layer.putalpha(spec_a)
            bg = Image.alpha_composite(bg, spec_layer)

        # Soft bottom inner bounce light.
        if bounce_opacity > 0.0:
            br, bgg, bb = bounce_color
            bounce_layer = Image.new("RGBA", (SIZE, SIZE), (br, bgg, bb, 0))
            bounce_a = self.bottom_bounce_alpha.point(
                lambda p: int(round(p * bounce_opacity))
            )
            bounce_layer.putalpha(bounce_a)
            bg = Image.alpha_composite(bg, bounce_layer)

        # Subtle dark bottom edge anchor.
        bevel_layer = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
        bevel_a = self.outer_bevel_alpha.point(lambda p: int(round(p * 0.24)))
        bevel_layer.putalpha(bevel_a)
        bg = Image.alpha_composite(bg, bevel_layer)

        # Crisp bright top rim (1.5px @ 128 = 6px @ 512).
        if top_rim_opacity > 0.0:
            rim_layer = Image.new("RGBA", (SIZE, SIZE), (255, 255, 255, 0))
            rim_a = self.top_rim_alpha.point(
                lambda p: int(round(p * top_rim_opacity))
            )
            rim_layer.putalpha(rim_a)
            bg = Image.alpha_composite(bg, rim_layer)

        # Clip cleanly to the continuous superellipse squircle mask.
        bg.putalpha(self.mask)
        return bg


def composite_glyph_with_shadow(
    base: Image.Image,
    glyph: Image.Image,
    finish: SquircleFinish,
    shadow_offset: Tuple[int, int] = (0, 10),
    shadow_blur: float = 14.0,
    shadow_opacity: float = 0.34,
    shadow_color: Color = (6, 12, 28),
) -> Image.Image:
    """Composite a foreground glyph onto the squircle with a soft optical drop shadow."""
    alpha = glyph.getchannel("A")
    shadow_a = ImageChops.offset(alpha, shadow_offset[0], shadow_offset[1])
    shadow_a = shadow_a.filter(ImageFilter.GaussianBlur(radius=shadow_blur))
    shadow_a = shadow_a.point(lambda p: int(round(p * shadow_opacity)))
    shadow_a = ImageChops.multiply(shadow_a, finish.mask)

    sr, sg, sb = shadow_color
    shadow_layer = Image.new("RGBA", (SIZE, SIZE), (sr, sg, sb, 0))
    shadow_layer.putalpha(shadow_a)

    # Clip glyph to squircle mask too so nothing leaks past the 6px margin.
    clipped_glyph = glyph.copy()
    clipped_glyph.putalpha(ImageChops.multiply(alpha, finish.mask))

    out = Image.alpha_composite(base, shadow_layer)
    out = Image.alpha_composite(out, clipped_glyph)
    return out


def draw_thick_line_rounded(
    draw: ImageDraw.ImageDraw,
    p0: Tuple[float, float],
    p1: Tuple[float, float],
    width: float,
    fill: ColorA,
) -> None:
    """Draw a smooth anti-aliased line segment with true semicircular end caps."""
    r = width * 0.5
    draw.line([p0, p1], fill=fill, width=int(round(width)))
    draw.ellipse([p0[0] - r, p0[1] - r, p0[0] + r, p0[1] + r], fill=fill)
    draw.ellipse([p1[0] - r, p1[1] - r, p1[0] + r, p1[1] + r], fill=fill)


def draw_polyline_rounded(
    draw: ImageDraw.ImageDraw,
    pts: Sequence[Tuple[float, float]],
    width: float,
    fill: ColorA,
) -> None:
    r = width * 0.5
    for i in range(len(pts) - 1):
        draw.line([pts[i], pts[i + 1]], fill=fill, width=int(round(width)))
    for px, py in pts:
        draw.ellipse([px - r, py - r, px + r, py + r], fill=fill)


def draw_cloud(
    layer: Image.Image,
    cx: float,
    cy: float,
    scale: float = 1.0,
    tint_top: Color = (255, 255, 255),
    tint_bot: Color = (224, 236, 250),
    opacity: int = 255,
) -> None:
    """Render a plump Apple Weather-style cloud with soft vertical shading."""
    mask = Image.new("L", (SIZE, SIZE), 0)
    dm = ImageDraw.Draw(mask)
    s = scale

    # Bottom flat-rounded base bar + 4 overlapping soft puffs.
    base_l = cx - 108 * s
    base_r = cx + 108 * s
    base_t = cy - 12 * s
    base_b = cy + 62 * s
    dm.rounded_rectangle([base_l, base_t, base_r, base_b], radius=38 * s, fill=255)

    puffs = [
        (cx - 64 * s, cy + 10 * s, 54 * s),
        (cx - 16 * s, cy - 30 * s, 68 * s),
        (cx + 46 * s, cy - 8 * s, 54 * s),
        (cx + 76 * s, cy + 16 * s, 44 * s),
    ]
    for px, py, pr in puffs:
        dm.ellipse([px - pr, py - pr, px + pr, py + pr], fill=255)

    # Soft shading gradient inside the cloud.
    grad = make_gradient([(0.0, tint_top), (0.62, tint_top), (1.0, tint_bot)], 90.0)
    if opacity < 255:
        mask = mask.point(lambda p: int(round(p * (opacity / 255.0))))
    grad.putalpha(mask)
    layer.alpha_composite(grad)


# ---------------------------------------------------------------------------
# Individual iOS 26 / macOS Tahoe Icon Renderers (21 icons)
# ---------------------------------------------------------------------------


def icon_launchpad(f: SquircleFinish) -> Image.Image:
    # Frosted translucent glass squircle with 3x3 colorful iOS mini-squircle app grid.
    base = f.make_base(
        [(0.0, (226, 236, 248)), (0.48, (186, 204, 226)), (1.0, (142, 164, 194))],
        angle_deg=135.0,
        top_rim_opacity=0.82,
        specular_opacity=0.34,
        bounce_opacity=0.30,
        extra_glows=[
            ((160, 140), 220, (255, 255, 255), 85),
            ((380, 390), 220, (110, 175, 255), 55),
        ],
    )
    # Slightly translucent frosted glass feel (alpha ~238 inside squircle).
    a = base.getchannel("A").point(lambda p: int(round(p * 0.94)))
    base.putalpha(a)

    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    tile_colors = [
        [(255, 96, 92), (255, 168, 52), (255, 214, 56)],
        [(52, 211, 128), (46, 196, 246), (59, 130, 246)],
        [(112, 92, 246), (192, 86, 244), (244, 96, 152)],
    ]
    tile_sz = 88
    gap = 26
    total = tile_sz * 3 + gap * 2
    start = (SIZE - total) // 2
    mini_mask = build_mini_squircle_mask(tile_sz, n=4.4)

    for r in range(3):
        for c in range(3):
            col = tile_colors[r][c]
            top_c = tuple(min(255, int(v * 1.18 + 20)) for v in col)
            bot_c = tuple(max(0, int(v * 0.78)) for v in col)
            tile = make_gradient([(0.0, top_c), (1.0, bot_c)], 125.0, size=tile_sz)
            # Subtle top gloss on each mini-squircle
            gloss = Image.new("RGBA", (tile_sz, tile_sz), (255, 255, 255, 0))
            dg = ImageDraw.Draw(gloss)
            dg.ellipse([-12, -32, tile_sz + 12, tile_sz // 2], fill=(255, 255, 255, 68))
            tile = Image.alpha_composite(tile, gloss)
            tile.putalpha(mini_mask)

            tx = start + c * (tile_sz + gap)
            ty = start + r * (tile_sz + gap)
            glyph.alpha_composite(tile, (tx, ty))

    return composite_glyph_with_shadow(
        base, glyph, f, shadow_offset=(0, 8), shadow_blur=10, shadow_opacity=0.28
    )


def icon_spotlight(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (44, 156, 255)), (0.52, (26, 92, 232)), (1.0, (16, 40, 148))],
        angle_deg=128.0,
        extra_glows=[((170, 150), 210, (120, 215, 255), 72)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    cx, cy = 228, 224
    r_out = 96
    r_in = 68
    # Translucent lens fill inside ring
    d.ellipse([cx - r_in, cy - r_in, cx + r_in, cy + r_in], fill=(255, 255, 255, 42))
    # Subtle crescent lens highlight
    d.arc(
        [cx - 54, cy - 54, cx + 54, cy + 54],
        start=205,
        end=275,
        fill=(255, 255, 255, 165),
        width=10,
    )
    # Crisp white outer lens ring
    d.ellipse(
        [cx - r_out, cy - r_out, cx + r_out, cy + r_out],
        outline=(255, 255, 255, 255),
        width=28,
    )
    # Rounded angled handle
    draw_thick_line_rounded(d, (292, 288), (366, 362), 34, (255, 255, 255, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_control_center(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (108, 122, 142)), (0.50, (66, 78, 96)), (1.0, (36, 44, 58))],
        angle_deg=125.0,
        top_rim_opacity=0.68,
        specular_opacity=0.28,
        extra_glows=[((180, 140), 240, (190, 210, 235), 48)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # Top pill (ON): frosted-bright pill outline & soft fill, solid white knob on right.
    pill_l, pill_r = 122, 390
    top_t, top_b = 140, 236
    d.rounded_rectangle(
        [pill_l, top_t, pill_r, top_b],
        radius=48,
        fill=(255, 255, 255, 128),
        outline=(255, 255, 255, 245),
        width=10,
    )
    # Knob on right
    kr = 36
    kcx, kcy = pill_r - 48, (top_t + top_b) // 2
    d.ellipse([kcx - kr, kcy - kr, kcx + kr, kcy + kr], fill=(255, 255, 255, 255))

    # Bottom pill (OFF): darker frosted track, solid white knob on left.
    bot_t, bot_b = 276, 372
    d.rounded_rectangle(
        [pill_l, bot_t, pill_r, bot_b],
        radius=48,
        fill=(255, 255, 255, 44),
        outline=(255, 255, 255, 210),
        width=10,
    )
    kcx2, kcy2 = pill_l + 48, (bot_t + bot_b) // 2
    d.ellipse([kcx2 - kr, kcy2 - kr, kcx2 + kr, kcy2 + kr], fill=(255, 255, 255, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_media(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (255, 102, 114)), (0.48, (250, 38, 72)), (1.0, (206, 18, 92))],
        angle_deg=135.0,
        extra_glows=[((175, 145), 220, (255, 165, 170), 65)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # Apple Music beamed double eighth-notes.
    # Angled top beam bar
    d.polygon(
        [(194, 152), (358, 118), (358, 166), (194, 200)],
        fill=(255, 255, 255, 255),
    )
    # Left stem + right stem
    d.rounded_rectangle([194, 158, 222, 344], radius=10, fill=(255, 255, 255, 255))
    d.rounded_rectangle([330, 126, 358, 312], radius=10, fill=(255, 255, 255, 255))

    # Tilted oval noteheads
    for ncx, ncy in [(176, 348), (312, 316)]:
        head = Image.new("RGBA", (140, 140), (0, 0, 0, 0))
        dh = ImageDraw.Draw(head)
        dh.ellipse([22, 36, 118, 104], fill=(255, 255, 255, 255))
        head = head.rotate(18, resample=Image.BICUBIC)
        glyph.alpha_composite(head, (ncx - 70, ncy - 70))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_shelf(f: SquircleFinish) -> Image.Image:
    # macOS Tahoe sky-blue glossy stacked folder icon.
    base = f.make_base(
        [(0.0, (118, 216, 255)), (0.50, (44, 158, 246)), (1.0, (14, 96, 210))],
        angle_deg=130.0,
        extra_glows=[((180, 140), 230, (185, 240, 255), 75)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # Back folder body + tab (slightly translucent cool-white).
    d.rounded_rectangle([112, 152, 236, 228], radius=24, fill=(224, 244, 255, 230))
    d.rounded_rectangle([112, 178, 400, 354], radius=30, fill=(216, 240, 255, 228))

    # Crisp paper sheet peeking out between back and front flaps.
    d.rounded_rectangle([136, 190, 376, 260], radius=14, fill=(255, 255, 255, 245))

    # Front glossy folder flap with subtle gradient.
    flap_mask = Image.new("L", (SIZE, SIZE), 0)
    dfm = ImageDraw.Draw(flap_mask)
    dfm.rounded_rectangle([108, 214, 404, 372], radius=32, fill=255)
    flap = make_gradient([(0.0, (255, 255, 255)), (1.0, (214, 238, 255))], 90.0)
    flap.putalpha(flap_mask)
    glyph.alpha_composite(flap)

    # Subtle emboss highlight line along top of front flap.
    d2 = ImageDraw.Draw(glyph)
    d2.rounded_rectangle([136, 226, 376, 234], radius=4, fill=(255, 255, 255, 210))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_workspaces(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (34, 206, 198)), (0.50, (36, 128, 222)), (1.0, (66, 54, 196))],
        angle_deg=132.0,
        extra_glows=[((165, 145), 220, (120, 245, 235), 65)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # 2x2 Spaces desktop windows (top-left active solid white, others frosted white).
    boxes = [
        (124, 134, 244, 242, True),
        (268, 134, 388, 242, False),
        (124, 268, 244, 376, False),
        (268, 268, 388, 376, False),
    ]
    for x0, y0, x1, y1, active in boxes:
        fill = (255, 255, 255, 250) if active else (255, 255, 255, 152)
        d.rounded_rectangle(
            [x0, y0, x1, y1],
            radius=24,
            fill=fill,
            outline=(255, 255, 255, 235),
            width=6,
        )
        # Mini window traffic-light / header bar hint
        bar_c = (38, 132, 224, 140) if active else (255, 255, 255, 120)
        d.rounded_rectangle([x0 + 18, y0 + 18, x1 - 18, y0 + 34], radius=7, fill=bar_c)

    return composite_glyph_with_shadow(base, glyph, f)


def draw_four_point_star(
    draw: ImageDraw.ImageDraw,
    cx: float,
    cy: float,
    outer_r: float,
    inner_r: float,
    fill: ColorA,
) -> None:
    """Smooth curved 4-point Apple Intelligence sparkle using dense polygon points."""
    pts: List[Tuple[float, float]] = []
    steps = 128
    for i in range(steps):
        ang = (i / steps) * math.tau
        # Superellipse-like astroid curve: |cos|^p + |sin|^p produces crisp concave star
        ca = math.cos(ang)
        sa = math.sin(ang)
        # Blend between outer_r at cardinal axes and inner_r at 45 degrees.
        lobe = abs(ca * sa) * 2.0  # 0 at axes, 1 at diagonals
        r = lerp(outer_r, inner_r, lobe ** 0.52)
        pts.append((cx + ca * r, cy + sa * r))
    draw.polygon(pts, fill=fill)


def icon_ask_neux(f: SquircleFinish) -> Image.Image:
    # Apple Intelligence iridescent violet-cyan-rose glowing 4-point sparkle.
    base = f.make_base(
        [(0.0, (44, 28, 96)), (0.50, (30, 20, 68)), (1.0, (18, 14, 44))],
        angle_deg=135.0,
        top_rim_opacity=0.65,
        specular_opacity=0.22,
        bounce_opacity=0.28,
        bounce_color=(165, 225, 255),
        extra_glows=[
            ((165, 170), 210, (72, 216, 255), 145),
            ((355, 185), 200, (255, 92, 188), 145),
            ((256, 355), 210, (148, 86, 255), 155),
        ],
    )
    # Soft iridescent halo under the main sparkle.
    base = add_radial_glow(base, (246, 260), 145, (255, 210, 255), 110)

    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    # Main 4-point sparkle filled with luminous cyan-white-rose gradient.
    star_mask = Image.new("L", (SIZE, SIZE), 0)
    ds = ImageDraw.Draw(star_mask)
    draw_four_point_star(ds, 232, 272, 126, 32, 255)
    # Secondary companion sparkles (cleanly separated from main sparkle tips).
    draw_four_point_star(ds, 354, 158, 46, 12, 255)
    draw_four_point_star(ds, 382, 232, 24, 7, 255)

    star_grad = make_gradient(
        [(0.0, (200, 250, 255)), (0.45, (255, 255, 255)), (1.0, (255, 196, 236))],
        angle_deg=135.0,
    )
    star_grad.putalpha(star_mask)
    glyph.alpha_composite(star_grad)

    return composite_glyph_with_shadow(
        base, glyph, f, shadow_offset=(0, 8), shadow_blur=18, shadow_opacity=0.45
    )


def draw_sun_disc(
    layer: Image.Image,
    cx: float,
    cy: float,
    radius: float,
) -> None:
    """Render a glowing Apple Weather golden sun disc."""
    # Soft golden atmospheric halo.
    halo = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    dh = ImageDraw.Draw(halo)
    hr = radius * 1.38
    dh.ellipse([cx - hr, cy - hr, cx + hr, cy + hr], fill=(255, 224, 96, 118))
    halo = halo.filter(ImageFilter.GaussianBlur(radius=22))
    layer.alpha_composite(halo)

    # Crisp golden-to-amber sun disc.
    mask = Image.new("L", (SIZE, SIZE), 0)
    dm = ImageDraw.Draw(mask)
    dm.ellipse([cx - radius, cy - radius, cx + radius, cy + radius], fill=255)
    sun = make_gradient([(0.0, (255, 242, 112)), (0.55, (255, 208, 42)), (1.0, (255, 152, 16))], 115.0)
    sun.putalpha(mask)
    layer.alpha_composite(sun)


def icon_weather_sun(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (82, 198, 255)), (0.50, (34, 146, 244)), (1.0, (18, 98, 212))],
        angle_deg=120.0,
        extra_glows=[((256, 256), 210, (255, 232, 130), 68)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw_sun_disc(glyph, 256, 256, 108)
    return composite_glyph_with_shadow(
        base, glyph, f, shadow_offset=(0, 10), shadow_blur=18, shadow_opacity=0.25
    )


def icon_weather_partly(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (82, 198, 255)), (0.52, (36, 144, 242)), (1.0, (20, 102, 212))],
        angle_deg=120.0,
        extra_glows=[((315, 190), 190, (255, 228, 128), 75)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw_sun_disc(glyph, 314, 198, 76)
    draw_cloud(glyph, 232, 286, scale=1.08)
    return composite_glyph_with_shadow(base, glyph, f)


def icon_weather_cloud(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (128, 156, 188)), (0.50, (84, 112, 148)), (1.0, (50, 72, 104))],
        angle_deg=122.0,
        extra_glows=[((200, 150), 220, (195, 218, 242), 55)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    # Subtle back cloud + bright front cloud.
    draw_cloud(
        glyph,
        290,
        228,
        scale=0.84,
        tint_top=(232, 240, 250),
        tint_bot=(188, 204, 226),
        opacity=215,
    )
    draw_cloud(glyph, 238, 282, scale=1.08)
    return composite_glyph_with_shadow(base, glyph, f)


def icon_weather_rain(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (48, 116, 196)), (0.52, (28, 72, 146)), (1.0, (16, 38, 92))],
        angle_deg=125.0,
        extra_glows=[((256, 360), 190, (66, 210, 255), 55)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw_cloud(glyph, 256, 222, scale=1.06)

    # 3 crisp angled cyan rain droplets below the cloud.
    d = ImageDraw.Draw(glyph)
    drops = [(192, 314, 174, 366), (262, 318, 244, 376), (332, 314, 314, 366)]
    for x0, y0, x1, y1 in drops:
        draw_thick_line_rounded(d, (x0, y0), (x1, y1), 22, (98, 228, 255, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_weather_storm(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (54, 58, 122)), (0.50, (32, 34, 82)), (1.0, (16, 16, 48))],
        angle_deg=128.0,
        extra_glows=[((256, 330), 170, (255, 206, 48), 75)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw_cloud(
        glyph, 256, 214, scale=1.04, tint_top=(244, 248, 255), tint_bot=(196, 210, 232)
    )

    # Vivid glowing golden lightning bolt.
    bolt_pts = [
        (274, 266),
        (222, 342),
        (258, 342),
        (234, 412),
        (312, 322),
        (272, 322),
        (298, 266),
    ]
    bolt_glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    dbg = ImageDraw.Draw(bolt_glow)
    dbg.polygon(bolt_pts, fill=(255, 204, 32, 160))
    bolt_glow = bolt_glow.filter(ImageFilter.GaussianBlur(radius=14))
    glyph.alpha_composite(bolt_glow)

    d = ImageDraw.Draw(glyph)
    d.polygon(bolt_pts, fill=(255, 222, 46, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_weather_snow(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (108, 198, 242)), (0.52, (58, 142, 206)), (1.0, (30, 92, 158))],
        angle_deg=124.0,
        extra_glows=[((256, 350), 190, (210, 244, 255), 62)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw_cloud(glyph, 256, 218, scale=1.05)

    d = ImageDraw.Draw(glyph)
    # Central 6-spoke snowflake + flanking crisp snow dots.
    sx, sy, sr = 256, 346, 34
    for k in range(3):
        ang = math.radians(k * 60 + 30)
        dx = math.cos(ang) * sr
        dy = math.sin(ang) * sr
        draw_thick_line_rounded(
            d, (sx - dx, sy - dy), (sx + dx, sy + dy), 11, (255, 255, 255, 255)
        )
    for dx, dy, r in [(178, 336, 13), (334, 336, 13), (204, 378, 10), (308, 378, 10)]:
        d.ellipse([dx - r, dy - r, dx + r, dy + r], fill=(242, 250, 255, 245))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_prayer(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (44, 212, 158)), (0.50, (16, 156, 126)), (1.0, (8, 96, 88))],
        angle_deg=130.0,
        extra_glows=[((210, 180), 210, (130, 255, 210), 62)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    # Crisp crescent moon using two-circle alpha difference.
    moon_mask = Image.new("L", (SIZE, SIZE), 0)
    dm = ImageDraw.Draw(moon_mask)
    dm.ellipse([130, 132, 366, 368], fill=255)
    cut = Image.new("L", (SIZE, SIZE), 0)
    dc = ImageDraw.Draw(cut)
    dc.ellipse([186, 108, 396, 318], fill=255)
    crescent = ImageChops.subtract(moon_mask, cut)

    # 5-point star nestled in the crescent curve.
    star_pts: List[Tuple[float, float]] = []
    scx, scy = 314, 198
    for i in range(10):
        ang = math.radians(-90 + i * 36)
        r = 38 if i % 2 == 0 else 16
        star_pts.append((scx + math.cos(ang) * r, scy + math.sin(ang) * r))
    ImageDraw.Draw(crescent).polygon(star_pts, fill=255)

    # Golden-white luminous fill.
    gold = make_gradient([(0.0, (255, 252, 232)), (1.0, (255, 224, 128))], 120.0)
    gold.putalpha(crescent)
    glyph.alpha_composite(gold)

    return composite_glyph_with_shadow(base, glyph, f)


def icon_clipboard(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (255, 184, 64)), (0.50, (255, 134, 28)), (1.0, (226, 84, 0))],
        angle_deg=128.0,
        extra_glows=[((180, 145), 220, (255, 232, 140), 68)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # White board body
    d.rounded_rectangle([144, 146, 368, 392], radius=34, fill=(255, 255, 255, 250))
    # Top clip clasp (layered pill)
    d.rounded_rectangle(
        [198, 114, 314, 174],
        radius=26,
        fill=(255, 240, 218, 255),
        outline=(235, 108, 12, 255),
        width=10,
    )
    d.ellipse([246, 134, 266, 154], fill=(235, 108, 12, 255))

    # 3 crisp rounded text lines etched onto the clipboard
    line_color = (238, 116, 18, 230)
    d.rounded_rectangle([182, 214, 330, 236], radius=11, fill=line_color)
    d.rounded_rectangle([182, 264, 330, 286], radius=11, fill=line_color)
    d.rounded_rectangle([182, 314, 282, 336], radius=11, fill=line_color)

    return composite_glyph_with_shadow(base, glyph, f)


def icon_sys_pulse(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (56, 66, 80)), (0.50, (32, 38, 48)), (1.0, (16, 20, 28))],
        angle_deg=128.0,
        top_rim_opacity=0.62,
        specular_opacity=0.22,
        bounce_opacity=0.22,
        bounce_color=(72, 255, 178),
        extra_glows=[((256, 264), 200, (32, 235, 148), 72)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    pts = [
        (96, 268),
        (164, 268),
        (196, 212),
        (228, 344),
        (268, 152),
        (308, 310),
        (338, 268),
        (416, 268),
    ]
    # Soft neon emerald glow behind ECG line.
    glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    dg = ImageDraw.Draw(glow)
    draw_polyline_rounded(dg, pts, 30, (48, 248, 162, 165))
    glow = glow.filter(ImageFilter.GaussianBlur(radius=14))
    glyph.alpha_composite(glow)

    # Crisp emerald-mint ECG trace with bright core.
    d = ImageDraw.Draw(glyph)
    draw_polyline_rounded(d, pts, 22, (64, 255, 172, 255))
    draw_polyline_rounded(d, pts, 10, (215, 255, 238, 255))

    return composite_glyph_with_shadow(
        base, glyph, f, shadow_offset=(0, 8), shadow_blur=14, shadow_opacity=0.42
    )


def icon_games(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (176, 92, 255)), (0.50, (132, 46, 242)), (1.0, (196, 32, 198))],
        angle_deg=132.0,
        extra_glows=[((170, 150), 220, (224, 158, 255), 68)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    # Build crisp white gamepad controller silhouette on a mask so D-pad & ABXY cut cleanly.
    mask = Image.new("L", (SIZE, SIZE), 0)
    dm = ImageDraw.Draw(mask)
    # Main body bridge
    dm.rounded_rectangle([140, 184, 372, 314], radius=56, fill=255)
    # Left & right sculpted grips
    dm.ellipse([104, 190, 224, 344], fill=255)
    dm.ellipse([288, 190, 408, 344], fill=255)
    # Bottom contour arch cutout for authentic controller silhouette
    dm.ellipse([196, 276, 316, 372], fill=0)

    # D-pad cutout on left
    dm.rounded_rectangle([152, 238, 212, 258], radius=6, fill=0)
    dm.rounded_rectangle([172, 218, 192, 278], radius=6, fill=0)

    # 4 ABXY button cutouts on right
    for bx, by in [(328, 222), (350, 244), (328, 266), (306, 244)]:
        dm.ellipse([bx - 10, by - 10, bx + 10, by + 10], fill=0)

    body = make_gradient([(0.0, (255, 255, 255)), (1.0, (238, 228, 255))], 90.0)
    body.putalpha(mask)
    glyph.alpha_composite(body)

    return composite_glyph_with_shadow(base, glyph, f)


def icon_dev(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (32, 68, 82)), (0.50, (18, 42, 54)), (1.0, (10, 24, 34))],
        angle_deg=128.0,
        top_rim_opacity=0.60,
        bounce_opacity=0.24,
        bounce_color=(96, 232, 255),
        extra_glows=[((256, 256), 210, (44, 212, 238), 64)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    # Crisp </> code brackets: cyan-tinted glow + luminous white-cyan strokes.
    left_pts = [(194, 192), (118, 256), (194, 320)]
    right_pts = [(318, 192), (394, 256), (318, 320)]
    slash = ((278, 174), (234, 338))

    glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    dg = ImageDraw.Draw(glow)
    draw_polyline_rounded(dg, left_pts, 32, (64, 230, 255, 130))
    draw_polyline_rounded(dg, right_pts, 32, (64, 230, 255, 130))
    draw_thick_line_rounded(dg, slash[0], slash[1], 30, (64, 230, 255, 130))
    glow = glow.filter(ImageFilter.GaussianBlur(radius=12))
    glyph.alpha_composite(glow)

    d = ImageDraw.Draw(glyph)
    draw_polyline_rounded(d, left_pts, 24, (236, 252, 255, 255))
    draw_polyline_rounded(d, right_pts, 24, (236, 252, 255, 255))
    draw_thick_line_rounded(d, slash[0], slash[1], 22, (98, 236, 255, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_revenue(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (58, 222, 164)), (0.50, (18, 182, 128)), (1.0, (6, 122, 88))],
        angle_deg=128.0,
        extra_glows=[((185, 150), 220, (150, 255, 212), 68)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(glyph)

    # Subtle translucent rising bars behind the upward growth arrow.
    bars = [
        (134, 312, 172, 376),
        (198, 276, 236, 376),
        (262, 242, 300, 376),
        (326, 206, 364, 376),
    ]
    for x0, y0, x1, y1 in bars:
        d.rounded_rectangle([x0, y0, x1, y1], radius=12, fill=(255, 255, 255, 118))

    # Crisp white upward growth trend line + arrowhead.
    trend = [(126, 294), (206, 232), (260, 260), (366, 154)]
    draw_polyline_rounded(d, trend, 24, (255, 255, 255, 255))
    draw_polyline_rounded(d, [(302, 154), (366, 154), (366, 218)], 24, (255, 255, 255, 255))

    return composite_glyph_with_shadow(base, glyph, f)


def icon_social(f: SquircleFinish) -> Image.Image:
    base = f.make_base(
        [(0.0, (255, 116, 146)), (0.50, (244, 62, 98)), (1.0, (198, 24, 72))],
        angle_deg=130.0,
        extra_glows=[((175, 145), 220, (255, 175, 195), 68)],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    mask = Image.new("L", (SIZE, SIZE), 0)
    dm = ImageDraw.Draw(mask)
    # Plump rounded chat speech bubble
    dm.ellipse([116, 134, 396, 356], fill=255)
    # Smooth speech tail at bottom-left
    dm.polygon([(146, 312), (124, 384), (206, 344)], fill=255)

    # 3 subtle typing dots cut cleanly inside bubble
    for dx in (202, 256, 310):
        dm.ellipse([dx - 15, 230, dx + 15, 260], fill=0)

    bubble = make_gradient([(0.0, (255, 255, 255)), (1.0, (255, 236, 242))], 90.0)
    bubble.putalpha(mask)
    glyph.alpha_composite(bubble)

    return composite_glyph_with_shadow(base, glyph, f)


def icon_automations(f: SquircleFinish) -> Image.Image:
    # iOS Shortcuts coral-pink to indigo gradient with layered overlapping rounded diamonds.
    base = f.make_base(
        [(0.0, (255, 98, 132)), (0.48, (164, 58, 176)), (1.0, (56, 56, 186))],
        angle_deg=135.0,
        extra_glows=[
            ((170, 145), 210, (255, 152, 172), 68),
            ((350, 370), 210, (92, 142, 255), 65),
        ],
    )
    glyph = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))

    def make_diamond(color_top: Color, color_bot: Color, alpha_scale: float) -> Image.Image:
        sq = 196
        m = Image.new("L", (sq, sq), 0)
        ImageDraw.Draw(m).rounded_rectangle([14, 14, sq - 14, sq - 14], radius=38, fill=255)
        tile = make_gradient([(0.0, color_top), (1.0, color_bot)], 135.0, size=sq)
        m = m.point(lambda p: int(round(p * alpha_scale)))
        tile.putalpha(m)
        # Rotate 45 deg and squish slightly vertically for Apple Shortcuts isometric perspective.
        rot = tile.rotate(45, resample=Image.BICUBIC, expand=True)
        w, h = rot.size
        return rot.resize((w, int(round(h * 0.64))), Image.LANCZOS)

    # Bottom luminous cyan-white diamond
    bot_d = make_diamond((136, 244, 255), (84, 190, 255), 0.92)
    bx = (SIZE - bot_d.width) // 2
    by = (SIZE - bot_d.height) // 2 + 46
    glyph.alpha_composite(bot_d, (bx, by))

    # Top luminous coral-rose-white overlapping diamond
    top_d = make_diamond((255, 244, 248), (255, 166, 198), 0.94)
    tx = (SIZE - top_d.width) // 2
    ty = (SIZE - top_d.height) // 2 - 42
    glyph.alpha_composite(top_d, (tx, ty))

    return composite_glyph_with_shadow(base, glyph, f)


ICON_SPECS: List[Tuple[str, Callable[[SquircleFinish], Image.Image]]] = [
    ("launchpad", icon_launchpad),
    ("spotlight", icon_spotlight),
    ("control_center", icon_control_center),
    ("media", icon_media),
    ("shelf", icon_shelf),
    ("workspaces", icon_workspaces),
    ("ask_neux", icon_ask_neux),
    ("weather_sun", icon_weather_sun),
    ("weather_partly", icon_weather_partly),
    ("weather_cloud", icon_weather_cloud),
    ("weather_rain", icon_weather_rain),
    ("weather_storm", icon_weather_storm),
    ("weather_snow", icon_weather_snow),
    ("prayer", icon_prayer),
    ("clipboard", icon_clipboard),
    ("sys_pulse", icon_sys_pulse),
    ("games", icon_games),
    ("dev", icon_dev),
    ("revenue", icon_revenue),
    ("social", icon_social),
    ("automations", icon_automations),
]


def main() -> None:
    repo_root = Path(__file__).resolve().parent.parent
    out_dir = repo_root / "crates" / "neux-dock" / "assets" / "icons"
    out_dir.mkdir(parents=True, exist_ok=True)

    finish = SquircleFinish()
    for name, renderer in ICON_SPECS:
        hi = renderer(finish)
        lo = hi.resize((OUT_SIZE, OUT_SIZE), Image.LANCZOS)
        out_path = out_dir / f"{name}.png"
        lo.save(out_path, format="PNG", optimize=True)
        size_kb = os.path.getsize(out_path) / 1024.0
        print(f"generated {out_path.name:20s} ({OUT_SIZE}x{OUT_SIZE}, {size_kb:.1f} KB)")

    print(f"Done: {len(ICON_SPECS)} iOS 26 / macOS Tahoe icons written to {out_dir}")


if __name__ == "__main__":
    main()
