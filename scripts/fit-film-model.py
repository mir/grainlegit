# /// script
# requires-python = ">=3.14"
# dependencies = ["numpy>=2.4,<3", "pymupdf>=1.26,<2", "scipy>=1.17,<2"]
# ///
"""Fit exposure-dependent grain, and write it to profiles/emulsions.json.

Reads the Kodak Vision3 500T datasheet listed in profiles/grain-calibration.md from one directory.
Its curves are vector artwork, so the script reads path coordinates instead of pixels.
"""

import argparse
from concurrent.futures import ProcessPoolExecutor
import json
import math
from pathlib import Path

import numpy as np
import pymupdf
from scipy.optimize import brentq
from scipy.signal import fftconvolve
from scipy.special import ndtr

PROFILES = Path(__file__).resolve().parents[1] / "profiles"
LOG_10 = math.log(10)

# Net density of the nodes of `dye_load_by_density` and `coarse_shift`.
DENSITY = np.array([0, 0.05, 0.1, 0.15, 0.2, 0.3, 0.45, 0.6, 0.8, 1.0, 1.3, 1.6, 2.0, 2.5])
# Random fog density of every layer. An estimate: datasheets give base plus fog as one number.
FOG = 0.08
# The scan reads the model's toe as linear light, where film has a real toe and scanners a black
# point. Kodak's full toe granularity would make shadows about four times as grainy on screen as
# middle grey, so the target follows this power of the model's contrast there. See the notes.
TOE_POWER = 0.6
TOE_FLOOR = 0.2

# Net density and RMS × 1000 (R, G, B) that the grain of each stock was calibrated to. The grey
# tone 128 of the stock sets the density where it is None.
TARGETS = {
    "ektar-100": (None, [7.47, 7.36, 13.62]),
    "gold-200": (None, [14.54, 18.58, 33.26]),
    "portra-400": (None, [14.56, 12.82, 15.96]),
    "vision3-500t": (1.0, [6.41, 7.09, 19.17]),
    "portra-160": (None, [11.45, 10.09, 12.56]),
    "portra-800": (None, [19.52, 17.19, 21.40]),
    "ultramax-400": (None, [18.51, 16.30, 20.29]),
    "superia-xtra-400": (1.0, [4.00, 4.00, 4.00]),
}


def drawings(path, page):
    with pymupdf.open(path) as document:
        return {item["seqno"]: item for item in document[page - 1].get_drawings()}


def kodak_granularity(directory):
    """RMS × 1000 of Vision3 500T by net density, for red, green and blue."""
    paths = drawings(directory / "v500t.pdf", 4)
    axis = paths[46]["rect"]
    assert abs(axis.y1 - 345.05) < 0.01, "Expected the July 2015 Kodak datasheet"
    decade = axis.y1 - paths[70]["rect"].y0 - paths[70]["rect"].height / 2

    def traces(sequence):
        result = []
        for _, start, end in paths[sequence]["items"]:
            if not result or start.x < result[-1][-1][0] - 0.001:
                result.append([(start.x, start.y)])
            result[-1].append((end.x, end.y))
        return [np.array(line) for line in result]

    blue, = traces(50)
    green, red = traces(51)
    result = []
    for sequence, grain in zip((49, 48, 47), (red, green, blue)):
        curve, = traces(sequence)
        x = np.linspace(curve[0, 0], curve[-1, 0], 2000)
        density = (curve[0, 1] - np.interp(x, curve[:, 0], curve[:, 1])) / axis.height * 3
        density = np.maximum.accumulate(density) + 1e-9 * np.arange(len(x))
        rms = 1000 * 10 ** (-3 + (axis.y1 - np.interp(x, grain[:, 0], grain[:, 1])) / decade)
        result.append((density, rms))
    return result


def aperture_overlap():
    """Autocorrelation of a 48 µm circular aperture sampled every micrometre."""
    edge = 25
    subpixels = (np.arange(32) + 0.5) / 32 - 0.5
    squares = (np.arange(-edge, edge + 1)[:, None] + subpixels) ** 2
    weights = (squares[:, :, None, None] + squares[None, None] <= 24**2).mean(axis=(1, 3))
    weights /= weights.sum()
    return fftconvolve(weights, weights[::-1, ::-1], mode="full")


OVERLAP = aperture_overlap()


def rms_of_clouds(layer, coarse, density, load):
    """RMS × 1000 of a flat field through the aperture. See estimate-grain.py."""
    radius = math.ceil(4 * max(cloud[0] for cloud in layer))
    exponent = np.zeros((4 * radius + 1,) * 2)
    for (sigma, peak, _), fraction in zip(layer, (1 - coarse, coarse)):
        edges = (np.arange(-radius, radius + 2) - 0.5) / sigma
        kernel = np.diff(ndtr(edges))
        kernel /= kernel.sum()
        stamp = peak * load * 2 * math.pi * sigma**2 * np.outer(kernel, kernel)
        loss = -np.expm1(-LOG_10 * stamp)
        rate = density * fraction * LOG_10 / loss.sum()
        exponent += rate * fftconvolve(loss, loss[::-1, ::-1], mode="full")
    start = (len(OVERLAP) - len(exponent)) // 2
    end = start + len(exponent)
    if start < 0:
        exponent = exponent[-start:start, -start:start]
        start, end = 0, len(OVERLAP)
    return 1000 * math.sqrt(np.log1p((OVERLAP[start:end, start:end] * np.expm1(exponent)).sum())) / LOG_10


def grey_density(profile, layer):
    exposure = ((128 / 255 + 0.055) / 1.055) ** 2.4 * 2 ** profile.get("exposure_balance_ev", [0] * 3)[layer]
    knee = profile["exposure_knee"]
    return profile["image_density_range"] * math.asinh(exposure / knee) / math.asinh(1 / knee)


def coarse_shift(density):
    """Log-odds of a dye cloud coming from a big, fast crystal, relative to middle grey. An estimate.

    Fast layers give nearly all the dye in the toe and little of what the upper scale adds.
    """
    return 2.2 * (np.exp(-density / 0.25) - math.exp(-0.55 / 0.25)) - 0.6 * (density - 0.55)


def coarse_fraction(profile_fraction, density):
    odds = math.log(profile_fraction / (1 - profile_fraction)) + coarse_shift(density)
    return 1 / (1 + math.exp(-odds))


def contrast_weight(density, reference):
    # The model's density per unit of log exposure is proportional to tanh(D / A).
    scale = 1.55 / math.asinh(1 / 0.25)
    ratio = math.tanh(density / scale) / math.tanh(reference / scale)
    return max(min(ratio, 1.0) ** TOE_POWER, TOE_FLOOR)


def fit_layer(job):
    layer, reference, target, density, shape = job
    fraction = layer[1][2]

    def rms(level, load):
        return rms_of_clouds(layer, coarse_fraction(fraction, level), level + FOG, load)

    at = lambda level: math.exp(np.interp(level, density, shape))
    base = brentq(lambda load: rms(reference, load) - target, 1e-3, 40, rtol=1e-6)
    loads = []
    for level in DENSITY:
        goal = target * at(level) / at(reference) * contrast_weight(level, reference)
        loads.append(brentq(lambda load: rms(level, load * base) - goal, 1e-4, 100, rtol=1e-5))
    return base, loads


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("datasheets", type=Path)
    args = parser.parse_args()

    # Cloud sizes, mid-tone fractions and starting loads are the ones calibrated for 0.19.
    base = json.loads((PROFILES / "negatives-0.19.json").read_bytes())
    path = PROFILES / "emulsions.json"
    profiles = json.loads(path.read_bytes())
    stocks = [(base["negative"], profiles["negative"], "generic")]
    stocks += [(old, new, old["id"]) for old, new in zip(base["negative_stocks"], profiles["negative_stocks"])]

    kodak = [(density, np.log(rms)) for density, rms in kodak_granularity(args.datasheets)]
    grid = np.linspace(0, 1.79, 180)
    relative = [np.interp(grid, density, rms) - np.interp(0.6, density, rms) for density, rms in kodak]
    average = (grid, np.mean(relative, axis=0))

    jobs = []
    for old, _, name in stocks:
        density, targets = TARGETS.get(name, (None, None))
        for layer in range(3):
            reference = density or grey_density(old, layer)
            fraction = old["layers"][layer][1][2]
            target = targets[layer] if targets else rms_of_clouds(old["layers"][layer], fraction, reference, 1)
            shape = kodak[layer] if name == "vision3-500t" else average
            jobs.append((old["layers"][layer], reference, target, *shape))
    with ProcessPoolExecutor() as pool:
        fits = list(pool.map(fit_layer, jobs))

    profiles["density_nodes"] = DENSITY.tolist()
    profiles["coarse_shift"] = np.round(coarse_shift(DENSITY), 3).tolist()
    for index, (old, new, name) in enumerate(stocks):
        fit = fits[3 * index:3 * index + 3]
        new["fog_grain"] = FOG
        new["layers"] = [[[size, float(f"{peak * scale:.4g}"), fraction] for size, peak, fraction in layer]
                         for layer, (scale, _) in zip(old["layers"], fit)]
        new["dye_load_by_density"] = [np.round(loads, 3).tolist() for _, loads in fit]
        print(name, "scale", [round(scale, 2) for scale, _ in fit])
        for _, loads in fit:
            print("   load", np.round(loads, 2))
    path.write_text(dump(profiles) + "\n")


def dump(value, indent=0):
    """JSON with one line per innermost list."""
    inner = " " * (indent + 2)
    if isinstance(value, dict):
        items = [f"{inner}{json.dumps(key)}: {dump(item, indent + 2)}" for key, item in value.items()]
        return "{\n" + ",\n".join(items) + "\n" + " " * indent + "}"
    if isinstance(value, list) and value and isinstance(value[0], (dict, list)):
        return "[\n" + ",\n".join(inner + dump(item, indent + 2 if isinstance(item, dict) else 99) if isinstance(item, dict)
                                  else inner + json.dumps(item) for item in value) + "\n" + " " * indent + "]"
    return json.dumps(value)


if __name__ == "__main__":
    main()
