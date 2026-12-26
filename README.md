<div align="center">

<img src="docs/readme/icon-512.png" width="112" alt="Grainlegit app icon: the name in cream serif type on grainy olive">

# Grainlegit

**Turn a phone photo into a film print, from the grain to the torn edge.**

[![Latest release](https://img.shields.io/github/v/release/mir/grainlegit?label=release&color=5a6b2f)](https://github.com/mir/grainlegit/releases/latest)
![Android 16+](https://img.shields.io/badge/Android-16%2B-5a6b2f)
![Rust and WGSL](https://img.shields.io/badge/Rust_+_WGSL-100%25_native-5a6b2f)
[![MIT license](https://img.shields.io/badge/license-MIT-5a6b2f)](LICENSE)

[**Download the APK**](https://github.com/mir/grainlegit/releases/latest) · [Looks](#one-tap-looks) · [Prints](#a-print-not-a-filter) · [Film](#eleven-films) · [Lens](#an-old-lens) · [Install](#install) · [How it works](docs/HOW-IT-WORKS.md)

</div>

![Six prints of the same market on a dark table. Golden has a folded corner, Storm is a black-and-white print folded into quarters, Platinum and Palladium have ragged edges and brushed borders, Faded is on frayed linen, and Gritty is on cotton. All have small tears](docs/readme/borders.webp)

<p align="center"><sub>One photo, six looks, each with a border and a tear or two.</sub></p>

Most film apps tint your photo and lay a noise texture over it. Grainlegit takes it through a lens, a negative, an enlarger and a sheet of paper or cloth. The grain isn't added to the picture. **The picture is made of it.**

- **Real grain.** Smaller negatives are grainier, and so is film that got too little light.
- **Real prints.** They have a surface, an edge and a history: borders, folds, tears and worn corners.
- **Instant.** Everything runs on the phone's GPU and follows your finger.
- **Private.** The app has no internet permission, so it can't upload your photos. No account, no ads, and an 8 MB download.

<p align="center">
  <img src="docs/readme/screen-looks.webp" width="24%" alt="The Looks tab: a strength slider above a row of previews, with Golden selected. A fold crosses a corner of the picture">
  <img src="docs/readme/screen-stocks.webp" width="24%" alt="The film stock picker with large previews of Kodak Gold 200 and Ektar 100">
  <img src="docs/readme/screen-lens.webp" width="24%" alt="The Lens tab at f/1.4 with vignette, glow, haze and softness">
  <img src="docs/readme/screen-print.webp" width="24%" alt="The Print tab on Cinema paper. While the Pattern depth slider moves, a square above it shows the pebbled surface from close by">
  <br>
  <sub>Looks, film stocks, lens and print.</sub>
</p>

## One-tap looks

![A sheet with the same picture in all twenty looks, from Clean and Natural to Palladium and Antique. Some have a fold, and some show linen, cotton or wool](docs/readme/looks.webp)

Twenty looks each set the film, the lens and the print in one tap, with a strength from 0 to 150%. Some prints are smooth and flat. Others are on cloth, or folded in half, into quarters or across a corner, and no two photos get the same folds.

Nothing is locked: open the other tabs and change any part. New photos open with **Clean**, which leaves them as they are.

## A print, not a filter

In the Print tab, your picture becomes an object.

![The same corner of an awning on four papers, enlarged. Gloss is smooth with a deep black. Cinema has fine pebbles. Matte has a much finer grain and a grey black. Platinum is soft and warm, and shows its cotton fibres](docs/readme/papers.webp)

![The same corner of a shop on three materials, enlarged. Cotton is an even grid. Linen is a coarse, uneven weave. Wool is covered with brushed fibres](docs/readme/fabrics.webp)

<p align="center"><sub>Top: Gloss, Cinema, Matte and Platinum. Bottom: cotton, linen and wool. All enlarged.</sub></p>

| Eight things to print on | |
| --- | --- |
| **Gloss**, **Matte**, **Cinema** | Colour papers. Skip the bleach for deep blacks and pale colours. |
| **Fibre** | Black-and-white paper, with grades from soft to hard. |
| **Platinum** | Iron, sunlight and rag paper. Mix in palladium for a browner print. |
| **Cotton**, **Linen**, **Wool** | Cloth, with ink that runs along the threads. |

None of these textures is a photo laid over yours. Threads are woven, wool is brushed and rag paper is pressed, a little differently for every picture. Each sheet has controls of its own, such as **Neps** for cotton, **Straw** for linen and **Curl** for wool. Or choose **None**, and keep a clean scan of the negative.

### Edges, folds and tears

![Three corners, enlarged. Platinum paper has a rough edge and brush strokes, linen loses threads, and wool has loose hairs](docs/readme/edges.webp)

- **Border** shows the whole sheet, lying on a table. Rag paper is ragged, linen frays and wool has loose hairs. Up to ten short tears and rubbed places show that the print was handled.
- **Border style** adds the black line of a filed negative carrier to fibre paper, or brush strokes to platinum.
- **Folds** go from a fresh crease, which only catches the light, to one where the picture cracks and the sheet splits.
- **Big tears** rips a print with a border up to four times. Move the slider again, and it rips in other places.

![Three tears, enlarged. Fibre paper splits along a ragged line, platinum shows its pulp, and wool parts straight along its threads](docs/readme/tears.webp)

Each side of a tear curls by itself and catches the light differently, stiff paper most of all.

Want a clean print? Borders and tears are off until you add a border, and one tap takes the folds out of a look.

## Eleven films

![Eight crops of a blue shutter and a white wall. Top: the photo, then Portra 400 on Super 16, 35 mm and 120, with finer grain each time. Bottom: Ektar 100, Gold 200, Vision3 500T and T-Max P3200 on 35 mm](docs/readme/grain.webp)

<p align="center"><sub>Small parts of a large picture. Top: the photo, then one film on three negative sizes. Bottom: four films on 35 mm.</sub></p>

- **Colour:** Kodak Portra 160, 400 and 800, Ektar 100, Gold 200, UltraMax 400, Vision3 500T, and Fujicolor Superia X-TRA 400.
- **Black and white:** Kodak Tri-X 400, T-Max 400 and T-Max P3200, with colour filters in front of the lens.

Choose a negative from Super 16 to 8×10, push or pull the development, or adjust the grain itself.

## An old lens

![The same picture at f/5.6, f/2.8 and f/1.4. The corners get darker and softer as the aperture opens](docs/readme/lens.webp)

At f/5.6 the lens is clean. Open it towards f/1.4, and the flaws of old glass come in together: dark corners, glow, haze and soft edges. Then set each one as you like.

## See what a slider does

![Ten small pictures. Exposure has grey steps, Temperature greys and colours, Grain amount three enlarged greys and Vignette a tiled wall, each with the usual value above the new one. Ink bleed, Fluff, Gaps, Ripples, Fibres and Felt marks show cloth and paper from close by](docs/readme/sliders.webp)

What does **Neps** mean, or **Coarse fraction**? Move the slider and look. A small picture above it shows what changes: the paper or cloth from close by, or a chart with the usual value on top and yours below. The charts go through the same film and print as your photo.

## The rest of the editor

- **Adjust:** exposure, tones, curves, white balance, colour and sharpening.
- **Crop** with your fingers: pinch, twist and drag. Perspective, flips and fixed ratios are there too.
- **Compare** with the original, zoom to 100%, and undo any step.
- **Return** to an edited photo and find every setting as you left it.
- **Save a copy** at full size, or replace the original. Android asks first, because replacing can't be undone.

<details>
<summary><b>Edits from older versions</b></summary>
<br>

They keep the look they were saved with, unless their paper is gone. Those open on the closest one: Soft, Warm and Silver on Cinema, Warm fibre on Fibre, Cyanotype on Platinum, and silk and leather on Cotton. Blue cyanotypes turn grey.

Tap **Update look** in the Print tab to print one on the current papers and with the current chemistry. If the film was pushed or pulled, the button is in the Film tab too, and if the lens is open, in the Lens tab. For edits from version 0.19 or earlier, it also switches to the current film and lens. Undo takes you back.

</details>

## Install

You need a 64-bit ARM phone with **Android 16 or later** and **Vulkan 1.3**.

1. Download the APK from the [latest release](https://github.com/mir/grainlegit/releases/latest).
2. Open it on your phone and allow the installation. It updates an earlier version and keeps your edits.

The app is tuned for Snapdragon 8 Elite Gen 5 and has been tested only on the Xiaomi 17 Ultra. TalkBack doesn't work yet.

### On a Mac

There is also a light editor for the browser, for photos that aren't on a phone. It has the same looks, films, papers and lens, and your photos never leave the computer. It needs Chrome, or Safari 26 or later, and [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/) to build it:

```sh
scripts/web setup    # once
scripts/web run      # then open http://localhost:8137
```

It has no curves, white balance picker or HDR, and doesn't keep your edits. Chrome can't open HEIC photos.

## How real is it?

The strength of the grain, the curves of the papers and the chemistry of platinum follow published measurements where we found them. The rest is estimated or tuned by eye, including the edges, folds and tears, and much of the cloth. [How Grainlegit works](docs/HOW-IT-WORKS.md) explains each step with drawings, and says [what is real and what isn't](docs/HOW-IT-WORKS.md#what-is-real-and-what-isnt).

## For developers

The app is all Rust, with no Java, Kotlin, Gradle or UI framework. The interface and the film run as WGSL shaders on one `wgpu` device.

| Path | What is there |
| --- | --- |
| [`renderer/`](renderer) | Film, lens, grain, enlarger and paper. Knows nothing of the app. |
| [`app/`](app) | Interface, gallery, export and Android packaging. |
| [`web/`](web) | The editor for a browser. |
| [`profiles/`](profiles) | The films' parameters and how they were calibrated. |
| [`docs/`](docs) | How the film, paper and cloth work, and how the code does. |
| [`scripts/`](scripts) | Build, release, and tools that fit the films and measure speed. |

```sh
cargo test --locked      # on a Mac, runs the whole editor without a phone
scripts/android setup    # Android SDK, NDK and Rust target, once
scripts/android run      # build, install and launch a test version
```

[Developing Grainlegit](docs/DEVELOPMENT.md) covers the architecture, how to measure speed, the film model's versions and releases.

## License

[MIT](LICENSE) covers the original code and documentation. The starting files came from the Filmgrain project in `album-turkey` at base commit `23c65d1`. Scans, datasets and manufacturers' documents stay at their sources, linked from the calibration notes. Third-party notices ship with each release.

Kodak, Portra, Ektar, Fujicolor and the other film names belong to their owners, who have no part in this project. The market picture on this page is a generated test image, rendered by the app's own engine.
