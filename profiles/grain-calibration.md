# Negative grain calibration

The reference targets below apply to every version of the film model. The [last section](#grain-tone-and-colour-by-exposure) covers what changes with exposure since 0.20.

The fit sets the peak optical density of the fine and coarse dye clouds in each layer. It matches the RMS density fluctuation through a 48 µm circular aperture. Cloud sizes and fine/coarse fractions use the existing profile estimates. The aperture measurements include scanner optics, and their spatial sampling does not resolve the fine clouds individually.

| Stock | Reference net density, R / G / B | Estimated RMS × 1000, R / G / B | Basis |
|---|---|---|---|
| Ektar 100 | 0.534 / 0.531 / 0.537 | 7.47 / 7.36 / 13.62 | Two Nikon Coolscan V ED uniform exposures |
| Gold 200 | 0.585 / 0.559 / 0.519 | 14.54 / 18.58 / 33.26 | Smooth patches from three Sony RAW negative captures per colour |
| Portra 400 | 0.626 / 0.615 / 0.606 | 14.56 / 12.82 / 15.96 | Relative Print Grain Index estimate, with the prior layer balance |
| Vision3 500T | 1.000 / 1.000 / 1.000 | 6.41 / 7.09 / 19.17 | Kodak’s diffuse RMS granularity curves, digitized from the vector artwork |
| Portra 160 | 0.592 / 0.587 / 0.582 | 11.45 / 10.09 / 12.56 | Relative Print Grain Index estimate |
| Portra 800 | 0.672 / 0.655 / 0.640 | 19.52 / 17.19 / 21.40 | Relative Print Grain Index estimate |
| UltraMax 400 | 0.581 / 0.561 / 0.536 | 18.51 / 16.30 / 20.29 | Relative Print Grain Index estimate |
| Superia X-TRA 400 | 1.000 / 1.000 / 1.000 | 4.00 / 4.00 / 4.00 | Fujifilm’s diffuse RMS granularity used as a target for each layer |

R, G, and B are the density measurement bands, corresponding to cyan, magenta, and yellow dye in the model. The still-photo presets use their model’s density at input sRGB code 128 as the reference. The estimates apply with the grain controls at 1×, unmodified coarse fractions, and full grain colour.

- **Ektar 100.** At 4,000 dpi the TIFFs sample every 6.35 µm. The fit treats the 14-bit-stepped codes as linear scanner samples despite the GIMP sRGB tag. Interpreting the tag as an encoding curve would roughly double the RMS estimate. The scans cover medium density, so the fit anchors them to the model’s middle gray. The two scans’ aperture RMS estimates agree within 2% in each channel. Their adjacent-pixel correlations span 0.61–0.65, equivalent to about a 4.5–4.8 µm Gaussian sigma for the combined film and scanner response. [Scan 03](https://commons.wikimedia.org/wiki/File:KodakEktar100GrainScan03.tif) · [Scan 04](https://commons.wikimedia.org/wiki/File:KodakEktar100GrainScan04.tif) · [Nikon scanner specifications](https://www.nikonusa.com/fileuploads/pdfs/2004_coolscan.pdf)
- **Gold 200.** The clear film border sets each capture’s base level. The fit uses approximately 10.75 µm per Bayer colour sample, selects smooth patches at net densities 0.25–0.65, and scales their RMS to the reference density using the model’s square-root density trend. It takes the median within each frame and then across the three frames. The sample estimates include scanner noise and remaining scene texture, so Gold has the most uncertain direct strength estimate. [Raw dataset](https://github.com/DhaliwalX/gold200-dataset)
- **Portra 400.** Kodak reports PGI 59 for Portra and 38 for Ektar at 8.8×. A fit to both stocks’ within-stock enlargement series gives about 26 PGI units per doubling of magnification. Treating a doubling of magnification as a doubling of RMS at a fixed output aperture gives a rough 1.74× Portra-to-Ektar strength target. This is a relative estimate under that assumption. The fit applies a single multiplier to Portra’s dye loads, preserving their relative balance. [Portra data](https://www.kodakprofessional.com/sites/default/files/2025-07/e4050.pdf) · [Ektar data](https://kodakprofessional.com/sites/default/files/2025-07/e4046.pdf)
- **Vision3 500T.** The script reads the individual density and granularity traces and subtracts each density trace’s base-plus-fog level before finding the RMS at net density 1. This anchors one density. The section below covers the rest of the curve. [Kodak data, page 4](https://www.kodak.com/content/products-brochures/Film/VISION3-500T-Color-Negative-Film-7219-TECHNICAL-DATA.pdf#page=4)
- **Portra 160, Portra 800, and UltraMax 400.** The fit scales Portra 400’s mid-gray RMS targets by `2^((stock PGI − Portra 400 PGI) / 26)`. The PGI comparisons are 50 and 70 versus 59 at 8.8× for Portra, and 46 versus 37 at 4.4× for UltraMax. The scale is an approximation. Cloud geometry, tone response, and colour balance are preset estimates. [Portra 160 data](https://www.kodakprofessional.com/sites/default/files/2025-07/e4051.pdf#page=3) · [Portra 800 data](https://kodakprofessional.com/sites/default/files/2025-07/e4040.pdf#page=3) · [UltraMax 400 data](https://www.kodakprofessional.com/sites/default/files/wysiwyg/pro/resources/E7023_max_400.pdf#page=3)
- **Superia X-TRA 400.** Fujifilm publishes a single granularity value at net density 1 through a 48 µm aperture. The preset uses that value for each layer and estimates cloud sizes, tone response, and colour balance. [Fujifilm data, page 5](https://asset.fujifilm.com/www/us/files/2025-06/8abba3dd9d004f44d1e9c7fdbdf5c520/films_superia-xtra400_datasheet_01.pdf#page=5)

The estimator removes the plane from each sample in log density, rejects tiles with outliers or excessive low-frequency structure, and measures density after averaging transmission. It predicts the equivalent aperture RMS from the cloud transmission-loss autocorrelation and solves for dye load using the model’s flat-field event rate.

Run the estimator with the two original Ektar TIFFs, the Gold ZIP, and the July 2015 Kodak PDF. It prints the scan measurements, targets, and fitted centre densities for the original four stocks.

```sh
uv run --python 3.14 scripts/estimate-grain.py \
  --ektar KodakEktar100GrainScan03.tif KodakEktar100GrainScan04.tif \
  --gold gold200-dataset-2026-10-14.zip \
  --vision3 VISION3-500T-Color-Negative-Film-7219-TECHNICAL-DATA.pdf
```

## Black-and-white films

| Stock | Published RMS × 1000 | Source |
|---|---|---|
| Tri-X 400 | 17 | [Kodak F-4017](https://www.kodakprofessional.com/sites/default/files/wysiwyg/film/f4017_trix_320400.pdf) |
| T-Max 400 | 10 | D-76, [Kodak F-4043](https://kodakprofessional.com/sites/default/files/wysiwyg/pro/resources/f4043_TMax_400.pdf) |
| T-Max P3200 | 18 | D-76, [Kodak F-4001](https://business.kodakmoments.com/sites/default/files/files/products/F4001.pdf) |

These are diffuse RMS granularity at net density 1 through a 48 µm aperture. The three layers of the model respond alike and are mixed by luma, which averages out part of their grain, so each layer is fitted to the figure divided by 0.75. Cloud sizes, coarse fractions, tone curves, colour sensitivity and the filters are **estimates**. Grain is assumed to grow with the square root of density. Ilford publishes no granularity for HP5 Plus, so it is not included.

`scripts/fit-film-model.py` without a directory fits only these films.

## Grain, tone and colour by exposure

`scripts/fit-film-model.py` fits the negatives of film model 2 and writes them to `emulsions.json`. `negatives-0.19.json` holds the earlier ones for older edits. The script starts from the 0.19 cloud sizes and rescales the dye loads, so that each stock still meets its target above at its reference density. Put the datasheets in one directory under the file names in `CURVES`, then run:

```sh
uv run --python 3.14 scripts/fit-film-model.py DATASHEET_DIRECTORY
```

| Field | What it does | Basis |
|---|---|---|
| `dye_load_by_density` | Dye per cloud by net density, relative to the reference | Kodak's granularity curves for Vision3 500T, one per layer. Every other stock uses the average shape of the three. **Estimate** for those stocks. |
| `coarse_shift` | Moves the mix towards large clouds in the toe and small ones above | **Estimate.** No published figure found. The dye loads are fitted after it, so it changes the texture of the grain and not its RMS. |
| `layer_shift_ev` | How far each layer's curve runs ahead of the mean of the three | Published characteristic curves of each stock. Fujifilm gives no reference exposure, so Superia assumes Kodak's value for ISO 400. |
| `interlayer` | How strongly the layers hold each other back | **Estimate** per stock. Published interimage measurements imply several times more, but they include the crosstalk of real dyes and sensitisers, which the model leaves out. |
| `intralayer` | The same within a layer, which sharpens edges | **Estimate**, 0.10 for every stock. |
| `fog_grain` | Density of random fog in unexposed film | **Estimate**, 0.08. Datasheets give base plus fog as one number. |

- **Less grain in the toe than Kodak measured.** Kodak's curve peaks near net density 0.2, at about 1.5 times its level at 0.6. The model reads its toe as linear light, where film has a real toe and scanners set a black point. The full amount would make shadows about four times as grainy on screen as middle grey. The target therefore falls with the 0.6th power of the model's contrast below the reference density, to no less than 0.2 of Kodak's figure. The model's grain instead rises to a net density of about 0.4 and then levels off or falls, depending on the layer.
- **Fog.** The scan subtracts the average fog, and a small black offset for each density makes up for grain that would fall below black. Black averages about 1 of 255 in every channel.
- **Inhibitor spread.** The layers act on each other over a Gaussian of 15 µm on the film. This is an estimate.
- **Saturation.** Holding back the neighbouring layers raises saturation by itself, so the renderer divides each stock's saturation by `1 + 1.5 × interlayer`.
- **Stock strength above 1×.** Exaggerating a stock does not exaggerate its layer curve shifts or edge effects, and `interlayer` stops at 2×.
