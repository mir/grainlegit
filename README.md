<div align="center">

<img src="docs/readme/icon-512.png" width="112" alt="Grainlegit app icon: the name in cream serif type on grainy olive">

# Grainlegit

**Turn a phone photo into a film print, from the grain to the frayed edge.**

[![Latest release](https://img.shields.io/github/v/release/mir/grainlegit?label=release&color=5a6b2f)](https://github.com/mir/grainlegit/releases/latest)
![Android 16+](https://img.shields.io/badge/Android-16%2B-5a6b2f)
![Rust and WGSL](https://img.shields.io/badge/Rust_+_WGSL-100%25_native-5a6b2f)
[![MIT license](https://img.shields.io/badge/license-MIT-5a6b2f)](LICENSE)

[**Download the APK**](https://github.com/mir/grainlegit/releases/latest) · [Looks](#twenty-looks) · [Prints](#the-print) · [Film](#the-film) · [Lens](#the-lens) · [Install](#install) · [How it works](docs/HOW-IT-WORKS.md)

</div>

![Six prints of the same market on a dark table. Golden has a folded corner, Storm is a black-and-white print folded into quarters, Platinum and Palladium have ragged edges and brushed borders, Faded is on wrinkled linen with a fringe, and Gritty is on cotton](docs/readme/one-photo.webp)

<p align="center"><sub>One photo and six looks, on a dark table.</sub></p>

Most film apps tint a photo and lay noise over it. Grainlegit sends yours through a lens, onto a negative, under an enlarger, and onto a sheet of paper or cloth. **The grain isn't added to the picture. The picture is made of it.**

It all runs on your phone, as fast as you move a slider. The app has no internet permission, no account and no ads.

<p align="center">
  <img src="docs/readme/tab-looks.webp" width="24%" alt="The Looks tab: a strength slider above a row of previews, with Golden selected. A fold crosses a corner of the picture">
  <img src="docs/readme/tab-film.webp" width="24%" alt="The film stock picker with a large preview of Kodak Gold 200">
  <img src="docs/readme/tab-lens.webp" width="24%" alt="The Lens tab at f/1.4 with vignette, glow, haze and softness">
  <img src="docs/readme/tab-print.webp" width="24%" alt="The Print tab with a print on linen. While the Border slider moves, a square above it shows a frayed corner from close by">
  <br>
  <sub>Looks, film, lens and print.</sub>
</p>

## Twenty looks

![A sheet with the same picture in all twenty looks, from Clean and Natural to Palladium and Antique. All but Clean have a border. Some have a faint fold, and some show linen, cotton or wool](docs/readme/twenty-looks.webp)

One tap sets the film, the lens and the print. A slider makes the look weaker or stronger, and the other tabs change any part of it. Every look but **Clean** has a border, and some have a soft fold, never in the same way on two photos.

## The print

### Paper

![The same corner of an awning on four papers, enlarged. Gloss is smooth with a deep black. Cinema has fine pebbles. Matte has a much finer grain and a grey black. Platinum is soft and warm, and shows its cotton fibres](docs/readme/papers.webp)

- **Gloss**, **Cinema** and **Matte**: colour papers. Keep the silver in them for deep blacks and pale colours.
- **Fibre**: black-and-white paper, from soft to hard.
- **Platinum**: a metal print on rag paper, brushed on by hand. Palladium makes it browner.

### Cloth

![The same corner of an awning on three fabrics, enlarged. Cotton is an even grid. Linen is a denser weave with thick and thin threads. Wool is a felt of short, curly fibres](docs/readme/cloth.webp)

- **Cotton**: fine and even.
- **Linen**: thick and thin threads, with flecks of straw.
- **Wool**: a felt of short, curly fibres in slightly different colours.

The app weaves the cloth thread by thread, a little differently for each photo, and the ink runs along the threads. **Wrinkles** go from ironed flat to crumpled.

### Edges

![Three corners, enlarged. Cotton and linen have a fringe of loose threads, and wool has a soft edge with a few long hairs](docs/readme/cloth-edges.webp)

The **Border** shows the whole sheet on a table. Make it wider or narrower, or turn it off. Cotton and linen fray, wool has a soft edge, and rag paper is ragged. Fibre can have the black line of a filed negative carrier, and platinum its brush strokes.

### Folds and tears

![Four tears, enlarged. Fibre paper splits along a ragged line, platinum shows its pulp, linen parts along its threads and leaves loose ends in the gap, and wool pulls apart softly](docs/readme/print-tears.webp)

Fold a print in half, into quarters or across a corner, from a fresh crease to a worn split. Tear a print with a border in up to four places. If you don't like where it tore, move the slider again.

## The film

![Eight crops of a blue shutter and a white wall. Top: the photo, then Portra 400 on Super 16, 35 mm and 120, with finer grain each time. Bottom: Ektar 100, Gold 200, Vision3 500T and T-Max P3200 on 35 mm](docs/readme/grain.webp)

<p align="center"><sub>Enlarged. Top: the photo, then one film on three negative sizes. Bottom: four films on 35 mm.</sub></p>

There are eleven films:

- **Colour:** Kodak Portra 160, 400 and 800, Ektar 100, Gold 200, UltraMax 400, Vision3 500T, and Fujicolor Superia X-TRA 400.
- **Black and white:** Kodak Tri-X 400, T-Max 400 and T-Max P3200, with colour filters.

Pick a negative from Super 16 to 8×10. The smaller it is, the bigger the grain. You can also push or pull the development.

## The lens

![The same picture at f/5.6, f/2.8 and f/1.4. The corners get darker and softer as the aperture opens](docs/readme/apertures.webp)

At f/5.6 the lens is clean. Towards f/1.4 it gets dark corners, glow, haze and soft edges, as old glass does. Each has a slider of its own.

## See what a slider does

![Ten small pictures. Exposure has grey steps, Temperature greys and colours, Grain amount three enlarged greys, Vignette a tiled wall and Wrinkles a piece of wool, each with the usual value above the new one. Ink bleed, Curl, Gaps, Fibres and Felt marks show cloth and paper from close by](docs/readme/slider-pictures.webp)

While you move a slider, a small picture shows what it changes: the paper or cloth from close by, or the usual value above yours.

## And the rest

- **Adjust** exposure, tones, curves, white balance, colour and sharpness.
- **Crop** with your fingers, straighten, flip and correct the perspective.
- **Compare** with the original, zoom to 100% and undo any step.
- **Save** a full-size copy or replace the original. Open the photo again, and every setting is still there.

## Install

You need a 64-bit ARM phone with **Android 16 or later** and **Vulkan 1.3**. Download the APK from the [latest release](https://github.com/mir/grainlegit/releases/latest), open it on the phone and allow the installation. Updates keep your edits.

The app has been tested only on the Xiaomi 17 Ultra (Snapdragon 8 Elite Gen 5). TalkBack doesn't work yet.

## How real is it?

The strength of the grain, the curves of the papers and the chemistry of platinum follow published measurements where there are any. The rest is estimated or tuned by eye, including the edges, folds and tears, and much of the cloth. [How Grainlegit works](docs/HOW-IT-WORKS.md) explains each step and says [what is real and what isn't](docs/HOW-IT-WORKS.md#what-is-real-and-what-isnt).

## For developers

The app is all Rust, and the interface and the film run as WGSL shaders on one `wgpu` device. There is no Java, Kotlin, Gradle or UI framework.

| Path | What is there |
| --- | --- |
| [`renderer/`](renderer) | Film, lens, grain, enlarger, paper and cloth. Knows nothing of the app. |
| [`app/`](app) | Interface, gallery, export and Android packaging. |
| [`profiles/`](profiles) | The films' parameters and how they were calibrated. |
| [`docs/`](docs) | How the film and the prints work, and how the code does. |
| [`scripts/`](scripts) | Build, release, and tools that fit the films and measure speed. |

```sh
cargo test --locked      # on a Mac, runs the whole editor without a phone
scripts/android setup    # Android SDK, NDK and Rust target, once
scripts/android run      # build, install and launch a test version
```

[Developing Grainlegit](docs/DEVELOPMENT.md) covers the architecture, measuring speed, and releases.

## License

[MIT](LICENSE) covers the original code and documentation. The starting files came from the Filmgrain project in `album-turkey` at base commit `23c65d1`. Scans, datasets and manufacturers' documents stay at their sources, linked from the calibration notes. Third-party notices ship with each release.

Kodak, Portra, Ektar, Fujicolor and the other film names belong to their owners, who have no part in this project. The market picture on this page is a generated test image, rendered by the app's own engine.
