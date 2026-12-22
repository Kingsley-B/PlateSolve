#!/usr/bin/env python3
"""
make_starfield.py - render realistic fake Fujifilm X-T30 star photos for
testing a plate solver, with the true answer saved alongside each image.

Each image comes with a .json "truth" file holding the exact pointing
(RA/Dec of the centre, roll), field of view, pixel scale, lens distortion
and the pixel positions of the catalogue stars in the frame. Your solver's
output can then be checked against it.

What is simulated
-----------------
* X-T30 APS-C sensor (23.5 x 15.6 mm), gnomonic (TAN) lens projection
* 16 mm and 50 mm lens presets (or any focal length)
* Star brightness from catalogue magnitude, star colour from B-V index
* Gaussian star images that stretch into "seagulls" towards the corners
  (coma), optional trailing for untracked shots
* Radial lens distortion, vignetting, a light-pollution sky gradient
* Shot noise + read noise, hot pixels, saturated bright stars
* Camera-style sRGB tone curve, 8-bit JPEG with EXIF (focal length, date,
  "FUJIFILM X-T30") so your app can read the lens from EXIF like a real file

Star catalogue
--------------
Best: the free HYG database (Hipparcos + Yale + Gliese, CC BY-SA 4.0),
hyg_v42.csv.gz from https://codeberg.org/astronexus/hyg (CURRENT folder).
Images rendered from it show the REAL sky, so a solver database built from
Hipparcos will solve them.

Without a catalogue (--synthetic) the script invents a random but
realistically distributed sky (correct star counts per magnitude, Milky Way
concentration). Good for testing star detection; it will NOT solve against
a real-sky database unless you build the database from the same synthetic
catalogue (saved as synthetic_catalogue.csv).

Requirements: Python 3.9+, numpy, Pillow   (pip install numpy pillow)

Examples
--------
  # The standard test set: 8 named targets + 4 random pointings, both lenses
  python make_starfield.py --catalogue hyg_v42.csv.gz --batch --out testdata

  # One image of the Carina Nebula with the 16 mm lens
  python make_starfield.py --catalogue hyg_v42.csv.gz --lens 16 --target carina

  # Exact pointing, 50 mm, rotated 30 degrees, trailed 12 px (untracked)
  python make_starfield.py --catalogue hyg_v42.csv.gz --lens 50 \
      --ra 201.7 --dec -47.5 --roll 30 --trail-px 12

  # No catalogue available: synthetic sky
  python make_starfield.py --synthetic --batch --out testdata_synthetic

Conventions (also written into every .json)
-------------------------------------------
* Pixel (0,0) is the top-left corner of the top-left pixel; x right, y down.
  The optical centre is at (width/2, height/2).
* roll_deg = 0 means north is straight up and east is to the LEFT (how the
  sky looks in an unmirrored photo). Positive roll turns the "up" direction
  from north towards east.
* RA/Dec are J2000 degrees. Proper motion is ignored (irrelevant at these
  scales).
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import gzip
import io
import json
import math
import os
import sys
from dataclasses import dataclass, field, asdict

import numpy as np
from PIL import Image
from PIL.TiffImagePlugin import IFDRational

# --------------------------------------------------------------------------
# Camera and lens models
# --------------------------------------------------------------------------

SENSOR_W_MM = 23.5
SENSOR_H_MM = 15.6
CROP_FACTOR = 1.53


@dataclass
class LensPreset:
    focal_mm: float
    f_number: float
    exposure_s: float
    iso: int
    limit_mag: float      # faintest star reaching SNR ~5 at frame centre
    fwhm_px: float        # star size at the centre, at 3000 px image width
    coma: float           # how much stars stretch radially at the corners
    k1: float             # radial distortion (negative = barrel)
    vignette: float       # brightness lost at the corners (0..1)


LENSES = {
    16: LensPreset(16, 2.8, 15, 3200, limit_mag=8.0, fwhm_px=1.9,
                   coma=0.9, k1=-0.035, vignette=0.45),
    50: LensPreset(50, 2.8, 10, 3200, limit_mag=9.5, fwhm_px=1.7,
                   coma=0.3, k1=-0.006, vignette=0.30),
}

# Interesting targets (J2000 RA, Dec in degrees). Mostly southern-sky
# friendly since you are observing from Sydney.
TARGETS = {
    "carina":     ("Carina Nebula (NGC 3372)", 161.265, -59.867),
    "omegacen":   ("Omega Centauri (NGC 5139)", 201.697, -47.480),
    "47tuc":      ("47 Tucanae (NGC 104)", 6.024, -72.081),
    "lmc":        ("Large Magellanic Cloud", 80.894, -69.756),
    "orion":      ("Orion Nebula (M42)", 83.822, -5.391),
    "lagoon":     ("Lagoon Nebula (M8)", 270.904, -24.387),
    "scp":        ("South Celestial Pole", 0.0, -89.5),
    "andromeda":  ("Andromeda Galaxy (M31)", 10.685, 41.269),
}


# --------------------------------------------------------------------------
# Catalogues
# --------------------------------------------------------------------------

@dataclass
class Catalogue:
    ra: np.ndarray        # degrees
    dec: np.ndarray       # degrees
    mag: np.ndarray
    ci: np.ndarray        # B-V colour index
    ident: list           # e.g. "HIP 32349" or "SYN 123"
    name: list            # proper name or ""
    source: str
    xyz: np.ndarray = field(init=False)

    def __post_init__(self):
        r, d = np.radians(self.ra), np.radians(self.dec)
        self.xyz = np.stack([np.cos(d) * np.cos(r),
                             np.cos(d) * np.sin(r),
                             np.sin(d)], axis=1)


def load_hyg(path: str, max_mag: float) -> Catalogue:
    opener = gzip.open if path.endswith(".gz") else open
    ra, dec, mag, ci, ident, name = [], [], [], [], [], []
    with opener(path, "rt", encoding="utf-8", newline="") as f:
        reader = csv.DictReader(f)
        cols = reader.fieldnames or []
        for need in ("ra", "dec", "mag"):
            if need not in cols:
                sys.exit(f"{path}: missing column '{need}' - is this a HYG csv?")
        for row in reader:
            try:
                m = float(row["mag"])
            except (TypeError, ValueError):
                continue
            if m > max_mag or m < -2.0:          # -26.7 is the Sun
                continue
            if row.get("proper", "") == "Sol":
                continue
            ra.append(float(row["ra"]))
            dec.append(float(row["dec"]))
            mag.append(m)
            try:
                ci.append(float(row.get("ci") or 0.6))
            except ValueError:
                ci.append(0.6)
            hip = (row.get("hip") or "").strip()
            ident.append(f"HIP {hip}" if hip else f"HYG {row.get('id', '?')}")
            name.append((row.get("proper") or "").strip())
    ra = np.array(ra)
    if ra.max() <= 24.0 + 1e-6:                  # HYG stores RA in hours
        ra = ra * 15.0
    print(f"Loaded {len(ra):,} stars to mag {max_mag} from {os.path.basename(path)}")
    return Catalogue(ra, np.array(dec), np.array(mag), np.array(ci),
                     ident, name, source=f"HYG ({os.path.basename(path)})")


# Equatorial (J2000) -> galactic rotation matrix
_EQ2GAL = np.array([[-0.0548755604, -0.8734370902, -0.4838350155],
                    [0.4941094279, -0.4448296300, 0.7469822445],
                    [-0.8676661490, -0.1980763734, 0.4559837762]])


def make_synthetic(seed: int, max_mag: float) -> Catalogue:
    """A fake sky with roughly real star counts: log10 N(<m) ~ 0.43 m + 1.15,
    concentrated towards the Milky Way."""
    rng = np.random.default_rng(seed)
    m_min, a = -1.5, 0.43
    n_total = int(10 ** (a * max_mag + 1.15))
    lo, hi = 10 ** (a * m_min), 10 ** (a * max_mag)
    mags = np.log10(rng.uniform(lo, hi, n_total)) / a
    # positions: uniform on the sphere, thinned by galactic latitude
    xyz = np.empty((0, 3))
    while len(xyz) < n_total:
        v = rng.normal(size=(n_total, 3))
        v /= np.linalg.norm(v, axis=1, keepdims=True)
        b = np.degrees(np.arcsin(np.clip(v @ _EQ2GAL.T, -1, 1)[:, 2]))
        w = 1 + 4 * np.exp(-np.abs(b) / 12.0)
        keep = rng.uniform(0, 5, len(v)) < w
        xyz = np.vstack([xyz, v[keep]])
    xyz = xyz[:n_total]
    ra = np.degrees(np.arctan2(xyz[:, 1], xyz[:, 0])) % 360
    dec = np.degrees(np.arcsin(xyz[:, 2]))
    ci = np.clip(rng.normal(0.65, 0.45, n_total), -0.35, 2.0)
    ident = [f"SYN {i}" for i in range(n_total)]
    print(f"Generated synthetic sky: {n_total:,} stars to mag {max_mag} (seed {seed})")
    return Catalogue(ra, dec, mags, ci, ident, [""] * n_total,
                     source=f"synthetic (seed {seed})")


def save_catalogue_csv(cat: Catalogue, path: str):
    with open(path, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["id", "ra_deg", "dec_deg", "mag", "ci"])
        for i in range(len(cat.ra)):
            w.writerow([cat.ident[i], f"{cat.ra[i]:.6f}", f"{cat.dec[i]:.6f}",
                        f"{cat.mag[i]:.3f}", f"{cat.ci[i]:.3f}"])


# --------------------------------------------------------------------------
# Geometry
# --------------------------------------------------------------------------

def camera_basis(ra0: float, dec0: float, roll: float):
    """Unit vectors: boresight, image-right, image-up (all in equatorial xyz)."""
    a, d, t = map(math.radians, (ra0, dec0, roll))
    bore = np.array([math.cos(d) * math.cos(a), math.cos(d) * math.sin(a), math.sin(d)])
    east = np.array([-math.sin(a), math.cos(a), 0.0])
    north = np.array([-math.sin(d) * math.cos(a), -math.sin(d) * math.sin(a), math.cos(d)])
    up = math.cos(t) * north + math.sin(t) * east
    right = -math.cos(t) * east + math.sin(t) * north
    return bore, right, up


def project(xyz, ra0, dec0, roll, f_px, width, height, k1):
    """Sky unit vectors -> pixel coordinates (with radial distortion).
    Returns x, y, and a mask of points in front of the camera."""
    bore, right, up = camera_basis(ra0, dec0, roll)
    z = xyz @ bore
    front = z > 1e-6
    zs = np.where(front, z, 1.0)
    X = f_px * (xyz @ right) / zs
    Y = f_px * (xyz @ up) / zs
    half_diag = 0.5 * math.hypot(width, height)
    r2 = (X * X + Y * Y) / half_diag ** 2
    s = 1 + k1 * r2
    return width / 2 + X * s, height / 2 - Y * s, front


def pixel_to_radec(x, y, ra0, dec0, roll, f_px, width, height, k1):
    """Inverse of project() (iterative distortion removal). For self-test."""
    half_diag = 0.5 * math.hypot(width, height)
    Xd, Yd = x - width / 2, -(y - height / 2)
    X, Y = Xd, Yd
    for _ in range(20):
        s = 1 + k1 * (X * X + Y * Y) / half_diag ** 2
        X, Y = Xd / s, Yd / s
    bore, right, up = camera_basis(ra0, dec0, roll)
    v = bore + (X / f_px) * right + (Y / f_px) * up
    v = v / np.linalg.norm(v)
    return math.degrees(math.atan2(v[1], v[0])) % 360, math.degrees(math.asin(v[2]))


# --------------------------------------------------------------------------
# Rendering
# --------------------------------------------------------------------------

def bv_to_rgb(ci):
    """Rough star colour from B-V, normalised to unit luminance."""
    pts = np.array([-0.4, 0.0, 0.4, 0.8, 1.2, 1.6, 2.0])
    r = np.array([0.62, 0.80, 1.00, 1.00, 1.00, 1.00, 1.00])
    g = np.array([0.72, 0.86, 0.97, 0.92, 0.82, 0.72, 0.62])
    b = np.array([1.00, 1.00, 0.93, 0.80, 0.62, 0.48, 0.36])
    rgb = np.stack([np.interp(ci, pts, r), np.interp(ci, pts, g),
                    np.interp(ci, pts, b)], axis=-1)
    lum = rgb @ np.array([0.2126, 0.7152, 0.0722])
    return rgb / lum[..., None]


def linear_to_srgb(x):
    x = np.clip(x, 0, 1)
    return np.where(x <= 0.0031308, 12.92 * x, 1.055 * np.power(x, 1 / 2.4) - 0.055)


@dataclass
class RenderSettings:
    lens: LensPreset
    width: int = 3000
    sky_level: float = 0.03       # linear sky brightness at centre (0..1)
    gradient: float = 0.8         # light-pollution gradient strength
    gradient_angle: float = 90.0  # direction the sky gets brighter (deg, 90 = down)
    trail_px: float = 0.0
    trail_angle: float = 0.0
    hot_pixels: int = 40
    jpeg_quality: int = 92
    noise: bool = True


def render(cat: Catalogue, ra0, dec0, roll, rs: RenderSettings, rng):
    lens = rs.lens
    W = rs.width
    H = int(round(W * SENSOR_H_MM / SENSOR_W_MM))
    pix_mm = SENSOR_W_MM / W
    f_px = lens.focal_mm / pix_mm
    scale = W / 3000.0                       # star sizes are quoted at 3000 px
    half_diag = 0.5 * math.hypot(W, H)

    # Stars that could land in the frame
    bore, _, _ = camera_basis(ra0, dec0, roll)
    max_angle = math.atan(half_diag / f_px) + math.radians(1.0)
    near = (cat.xyz @ bore) > math.cos(max_angle)
    idx = np.nonzero(near & (cat.mag <= lens.limit_mag + 1.5))[0]
    x, y, front = project(cat.xyz[idx], ra0, dec0, roll, f_px, W, H, lens.k1)
    pad = 10
    inside = front & (x > -pad) & (x < W + pad) & (y > -pad) & (y < H + pad)
    idx, x, y = idx[inside], x[inside], y[inside]

    # Coordinates of every pixel centre relative to the optical centre
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    rx, ry = (xx + 0.5 - W / 2), (yy + 0.5 - H / 2)
    r2n = (rx * rx + ry * ry) / half_diag ** 2
    vig = np.clip(1 - lens.vignette * r2n, 0.05, 1).astype(np.float32)

    # Sky background with a light-pollution gradient
    ga = math.radians(rs.gradient_angle)
    t = (rx * math.cos(ga) + ry * math.sin(ga)) / half_diag      # -1..1
    sky = rs.sky_level * (1 + rs.gradient * np.clip(t + 0.3, 0, None) ** 1.5)
    lp_colour = np.array([1.0, 0.86, 0.68], dtype=np.float32)    # sodium/LED mix
    img = (sky * vig)[..., None] * lp_colour

    # Flux scale: a limit_mag star has SNR ~5 at the centre
    read = 0.004
    k_shot = 4e-4
    sigma_bg = math.sqrt(read ** 2 + k_shot * rs.sky_level)
    sigma_psf = lens.fwhm_px * scale / 2.3548
    npix = 4 * math.pi * sigma_psf ** 2
    f_lim = 5 * sigma_bg * math.sqrt(npix)
    flux = f_lim * 10 ** (-0.4 * (cat.mag[idx] - lens.limit_mag))
    colours = bv_to_rgb(cat.ci[idx]).astype(np.float32)

    trail_dx = rs.trail_px * scale * math.cos(math.radians(rs.trail_angle))
    trail_dy = rs.trail_px * scale * math.sin(math.radians(rs.trail_angle))
    n_trail = max(1, int(math.ceil(rs.trail_px * scale)) * 2)

    for xi, yi, fl, col in zip(x, y, flux, colours):
        rr = math.hypot(xi - W / 2, yi - H / 2) / half_diag
        s_rad = sigma_psf * (1 + lens.coma * rr * rr * 2.0)    # radial stretch
        s_tan = sigma_psf * (1 + lens.coma * rr * rr * 0.4)
        bright = fl / f_lim
        halo = bright > 300
        R = int(math.ceil(4 * max(s_rad, s_tan) + abs(trail_dx) + abs(trail_dy))) + 2
        if halo:
            R = max(R, int(6 * sigma_psf * 4) + 2)
        x0, x1 = int(xi) - R, int(xi) + R + 1
        y0, y1 = int(yi) - R, int(yi) + R + 1
        cx0, cx1, cy0, cy1 = max(x0, 0), min(x1, W), max(y0, 0), min(y1, H)
        if cx0 >= cx1 or cy0 >= cy1:
            continue
        gx = np.arange(cx0, cx1, dtype=np.float32) + 0.5
        gy = np.arange(cy0, cy1, dtype=np.float32) + 0.5
        GX, GY = np.meshgrid(gx, gy)
        # radial unit vector at this star (for coma orientation)
        ux, uy = xi - W / 2, yi - H / 2
        un = math.hypot(ux, uy) or 1.0
        ux, uy = ux / un, uy / un
        stamp = np.zeros_like(GX)
        for k in range(n_trail):
            fr = (k + 0.5) / n_trail - 0.5 if n_trail > 1 else 0.0
            dx = GX - (xi + fr * trail_dx)
            dy = GY - (yi + fr * trail_dy)
            a = dx * ux + dy * uy
            b = -dx * uy + dy * ux
            stamp += np.exp(-0.5 * ((a / s_rad) ** 2 + (b / s_tan) ** 2))
        stamp *= fl / (2 * math.pi * s_rad * s_tan * n_trail)
        if halo:                                   # faint glow round bright stars
            sh = sigma_psf * 4
            d2 = (GX - xi) ** 2 + (GY - yi) ** 2
            stamp += 0.04 * fl * np.exp(-0.5 * d2 / sh ** 2) / (2 * math.pi * sh * sh)
        img[cy0:cy1, cx0:cx1] += (stamp * vig[cy0:cy1, cx0:cx1])[..., None] * col

    # Noise
    if rs.noise:
        sigma = np.sqrt(read ** 2 + k_shot * np.clip(img, 0, None))
        img = img + rng.normal(size=img.shape).astype(np.float32) * sigma
        # hot pixels (single pixels, often one colour)
        for _ in range(rs.hot_pixels):
            hx, hy = rng.integers(0, W), rng.integers(0, H)
            v = rng.uniform(0.15, 1.0)
            if rng.uniform() < 0.5:
                img[hy, hx, rng.integers(0, 3)] += v
            else:
                img[hy, hx, :] += v

    out = (linear_to_srgb(img) * 255 + 0.5).astype(np.uint8)

    # Truth: catalogue stars inside the frame, brightest first
    in_frame = (x >= 0) & (x < W) & (y >= 0) & (y < H)
    order = np.argsort(cat.mag[idx][in_frame])
    sel = idx[in_frame][order]
    sx, sy = x[in_frame][order], y[in_frame][order]
    stars = []
    for j, i in enumerate(sel):
        if cat.mag[i] > lens.limit_mag + 0.5 or len(stars) >= 500:
            break
        stars.append({"id": cat.ident[i], "name": cat.name[i],
                      "ra_deg": round(float(cat.ra[i]), 6),
                      "dec_deg": round(float(cat.dec[i]), 6),
                      "mag": round(float(cat.mag[i]), 2),
                      "x": round(float(sx[j]), 2), "y": round(float(sy[j]), 2)})

    geom = {
        "width": W, "height": H, "focal_length_px": f_px,
        "pixel_scale_arcsec": math.degrees(math.atan(1 / f_px)) * 3600,
        "fov_deg": [2 * math.degrees(math.atan(W / 2 / f_px)),
                    2 * math.degrees(math.atan(H / 2 / f_px))],
        "stars_rendered": int(len(idx)),
        "stars_brighter_than_limit": int(np.sum(cat.mag[idx][in_frame] <= lens.limit_mag)),
    }
    return out, stars, geom


# --------------------------------------------------------------------------
# Output
# --------------------------------------------------------------------------

def make_exif(lens: LensPreset, when: dt.datetime, description: str):
    exif = Image.Exif()
    exif[0x010F] = "FUJIFILM"                         # Make
    exif[0x0110] = "X-T30"                            # Model
    exif[0x010E] = description                        # ImageDescription
    exif[0x0132] = when.strftime("%Y:%m:%d %H:%M:%S")  # DateTime
    ifd = exif.get_ifd(0x8769)                        # Exif sub-IFD
    ifd[0x9003] = when.strftime("%Y:%m:%d %H:%M:%S")  # DateTimeOriginal
    ifd[0x9011] = "+00:00"                            # OffsetTimeOriginal (UTC)
    ifd[0x920A] = IFDRational(int(round(lens.focal_mm * 10)), 10)   # FocalLength
    ifd[0xA405] = int(round(lens.focal_mm * CROP_FACTOR))          # 35mm equiv
    ifd[0x829D] = IFDRational(int(round(lens.f_number * 10)), 10)  # FNumber
    ifd[0x829A] = IFDRational(int(lens.exposure_s), 1)              # ExposureTime
    ifd[0x8827] = lens.iso                                          # ISO
    return exif


def slugify(s: str) -> str:
    return "".join(c.lower() if c.isalnum() else "_" for c in s).strip("_")


def write_image(cat, ra0, dec0, roll, rs, rng, out_dir, stem, label, when):
    img, stars, geom = render(cat, ra0, dec0, roll, rs, rng)
    os.makedirs(out_dir, exist_ok=True)
    jpg = os.path.join(out_dir, stem + ".jpg")
    desc = f"SYNTHETIC test image: {label} | RA {ra0:.4f} Dec {dec0:.4f} roll {roll:.2f}"
    Image.fromarray(img, "RGB").save(jpg, quality=rs.jpeg_quality,
                                     exif=make_exif(rs.lens, when, desc))
    truth = {
        "image": os.path.basename(jpg),
        "synthetic": True,
        "label": label,
        "catalogue": cat.source,
        "camera": "FUJIFILM X-T30 (simulated)",
        "sensor_mm": [SENSOR_W_MM, SENSOR_H_MM],
        "lens_focal_mm": rs.lens.focal_mm,
        "time_utc": when.isoformat(),
        "center": {"ra_deg": round(ra0, 6), "dec_deg": round(dec0, 6),
                   "pixel": [geom["width"] / 2, geom["height"] / 2]},
        "roll_deg": round(roll, 4),
        "roll_convention": "0 = north up, east left; positive turns 'up' from north towards east",
        "pixel_convention": "(0,0) = top-left corner of top-left pixel; x right, y down",
        "distortion": {"model": "x_d = x_u * (1 + k1 * r^2), r = radius / half-diagonal",
                       "k1": rs.lens.k1},
        "trail_px": rs.trail_px, "trail_angle_deg": rs.trail_angle,
        "limit_mag": rs.lens.limit_mag,
        **geom,
        "stars": stars,
    }
    with open(os.path.join(out_dir, stem + ".json"), "w") as f:
        json.dump(truth, f, indent=1)
    print(f"  {stem}.jpg  {geom['fov_deg'][0]:.1f}x{geom['fov_deg'][1]:.1f} deg, "
          f"{geom['stars_brighter_than_limit']} stars <= mag {rs.lens.limit_mag}")
    return truth


def random_pointing(rng, dec_max=40.0):
    while True:
        v = rng.normal(size=3)
        v /= np.linalg.norm(v)
        dec = math.degrees(math.asin(v[2]))
        if dec <= dec_max:
            return math.degrees(math.atan2(v[1], v[0])) % 360, dec


def lens_from_args(args) -> LensPreset:
    if args.focal and args.focal not in LENSES:
        base = LENSES[16] if args.focal < 33 else LENSES[50]
        return LensPreset(args.focal, base.f_number, base.exposure_s, base.iso,
                          base.limit_mag + 2.5 * math.log10(args.focal / base.focal_mm),
                          base.fwhm_px, base.coma, base.k1, base.vignette)
    lens = LENSES[args.focal or args.lens]
    if args.limit_mag is not None:
        lens = LensPreset(**{**asdict(lens), "limit_mag": args.limit_mag})
    if args.k1 is not None:
        lens = LensPreset(**{**asdict(lens), "k1": args.k1})
    return lens


def main():
    p = argparse.ArgumentParser(description="Render fake X-T30 star photos with known pointing.",
                                formatter_class=argparse.RawDescriptionHelpFormatter,
                                epilog="Targets: " + ", ".join(TARGETS))
    src = p.add_mutually_exclusive_group(required=True)
    src.add_argument("--catalogue", help="HYG csv or csv.gz")
    src.add_argument("--synthetic", action="store_true", help="use an invented sky")
    p.add_argument("--synthetic-seed", type=int, default=1)
    p.add_argument("--lens", type=int, choices=sorted(LENSES), default=16)
    p.add_argument("--focal", type=float, help="any focal length in mm (overrides --lens)")
    where = p.add_mutually_exclusive_group()
    where.add_argument("--target", choices=sorted(TARGETS))
    where.add_argument("--random", type=int, metavar="N", help="N random pointings")
    where.add_argument("--batch", action="store_true", help="standard test set, both lenses")
    p.add_argument("--ra", type=float, help="centre RA in degrees")
    p.add_argument("--dec", type=float, help="centre Dec in degrees")
    p.add_argument("--roll", type=float, help="roll in degrees (default random)")
    p.add_argument("--width", type=int, default=3000,
                   help="image width in px (3000 ~ phone-transfer size, 6240 = full res)")
    p.add_argument("--sky", type=float, default=0.03, help="sky brightness (0.01 dark .. 0.08 city)")
    p.add_argument("--gradient", type=float, default=0.8)
    p.add_argument("--trail-px", type=float, default=0.0, help="star trail length (untracked)")
    p.add_argument("--trail-angle", type=float, default=20.0)
    p.add_argument("--limit-mag", type=float, help="override the lens preset")
    p.add_argument("--k1", type=float, help="override lens distortion")
    p.add_argument("--no-noise", action="store_true")
    p.add_argument("--time", help="UTC capture time, ISO format (default now)")
    p.add_argument("--seed", type=int, default=42)
    p.add_argument("--out", default="testdata")
    args = p.parse_args()

    rng = np.random.default_rng(args.seed)
    when = (dt.datetime.fromisoformat(args.time) if args.time
            else dt.datetime.now(dt.timezone.utc).replace(microsecond=0))
    if when.tzinfo is None:
        when = when.replace(tzinfo=dt.timezone.utc)

    max_mag = 11.0
    if args.catalogue:
        cat = load_hyg(args.catalogue, max_mag)
    else:
        cat = make_synthetic(args.synthetic_seed, max_mag)
        os.makedirs(args.out, exist_ok=True)
        path = os.path.join(args.out, "synthetic_catalogue.csv")
        save_catalogue_csv(cat, path)
        print(f"Saved the synthetic catalogue to {path}")

    def settings(lens, **kw):
        return RenderSettings(lens=lens, width=args.width, sky_level=kw.get("sky", args.sky),
                              gradient=args.gradient,
                              gradient_angle=float(rng.uniform(0, 360)) if kw.get("rand_grad") else 90.0,
                              trail_px=kw.get("trail", args.trail_px),
                              trail_angle=args.trail_angle, noise=not args.no_noise)

    def roll_value():
        return args.roll if args.roll is not None else float(rng.uniform(-180, 180))

    if args.batch:
        print(f"Writing the standard test set to {args.out}/")
        for lens_mm in sorted(LENSES):
            lens = LENSES[lens_mm]
            for key, (label, ra, dec) in TARGETS.items():
                write_image(cat, ra, dec, roll_value(),
                            settings(lens, sky=float(rng.uniform(0.015, 0.05)), rand_grad=True),
                            rng, args.out, f"{lens_mm}mm_{key}", label, when)
            for k in range(4):
                ra, dec = random_pointing(rng)
                write_image(cat, ra, dec, roll_value(),
                            settings(lens, sky=float(rng.uniform(0.015, 0.05)), rand_grad=True),
                            rng, args.out, f"{lens_mm}mm_random{k + 1}", "random pointing", when)
        # Harder cases for the 16 mm lens
        lens = LENSES[16]
        write_image(cat, *TARGETS["carina"][1:], roll_value(),
                    settings(lens, trail=10.0), rng, args.out,
                    "16mm_hard_trailed", "Carina, untracked (trailed)", when)
        write_image(cat, *TARGETS["omegacen"][1:], roll_value(),
                    settings(lens, sky=0.09), rng, args.out,
                    "16mm_hard_brightsky", "Omega Cen, bright city sky", when)
        return

    lens = lens_from_args(args)
    rs = settings(lens)
    if args.random:
        for k in range(args.random):
            ra, dec = random_pointing(rng)
            write_image(cat, ra, dec, roll_value(), rs, rng, args.out,
                        f"{int(lens.focal_mm)}mm_random{k + 1}", "random pointing", when)
    elif args.target:
        label, ra, dec = TARGETS[args.target]
        write_image(cat, ra, dec, roll_value(), rs, rng, args.out,
                    f"{int(lens.focal_mm)}mm_{args.target}", label, when)
    elif args.ra is not None and args.dec is not None:
        write_image(cat, args.ra, args.dec, roll_value(), rs, rng, args.out,
                    f"{int(lens.focal_mm)}mm_ra{args.ra:.2f}_dec{args.dec:.2f}",
                    "custom pointing", when)
    else:
        p.error("choose --batch, --target, --random N, or --ra/--dec")


if __name__ == "__main__":
    main()
