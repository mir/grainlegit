<div align="center">

<img src="docs/readme/icon-512.png" width="112" alt="Grainlegit app icon: the name in cream serif type on grainy olive">

# Grainlegit

**Turn a phone photo into a film print you could almost pick up.**

[![Latest release](https://img.shields.io/github/v/release/mir/grainlegit?label=release&color=5a6b2f)](https://github.com/mir/grainlegit/releases/latest)
![Android 16+](https://img.shields.io/badge/Android-16%2B-5a6b2f)
![Rust and WGSL](https://img.shields.io/badge/Rust_+_WGSL-100%25_native-5a6b2f)
[![MIT license](https://img.shields.io/badge/license-MIT-5a6b2f)](LICENSE)

[**Download the APK**](https://github.com/mir/grainlegit/releases/latest) · [Looks](#twenty-looks) · [Prints](#the-print) · [Film](#the-film) · [Lens](#the-lens) · [Install](#install) · [How it works](docs/HOW-IT-WORKS.md)

</div>

![Six prints of the same market, each on a pale table with a soft shadow. Golden and Vivid have bent corners, Storm is a folded black-and-white print with a black line around it, Platinum has brush strokes in its border, Faded is on wrinkled linen, and Dream is on wool](docs/readme/six-looks.webp)

<p align="center"><sub>One photo, six looks. The lamp stands on the left.</sub></p>

Most film apps tint a photo and lay noise over it. Grainlegit sends yours through a lens, onto a negative, under an enlarger, and onto a sheet of paper or cloth. Then it puts the print on a table, beside a lamp. **The grain isn't added to the picture. The picture is made of it.**

It all runs on your phone and follows your finger. The app has no internet permission, no account and no ads.

<p align="center">
  <img src="docs/readme/screen-looks.webp" width="24%" alt="The Looks tab: a strength slider above a row of previews, with Golden selected. The print has a fold across a corner and a soft shadow">
  <img src="docs/readme/screen-film.webp" width="24%" alt="The film stock picker with a large preview of Gold 200">
  <img src="docs/readme/screen-lens.webp" width="24%" alt="The Lens tab at f/1.4 with vignette, glow, haze and softness">
  <img src="docs/readme/screen-print.webp" width="24%" alt="The Print tab with a print on linen. While the Border slider moves, a square above it shows a frayed corner from close by">
  <br>
  <sub>Looks, film, lens and print.</sub>
</p>

## Twenty looks

![The same picture in all twenty looks, from Clean and Natural to Palladium and Antique. All but Clean are prints with a border. Some have a faint fold, and some are on linen, cotton or wool](docs/readme/every-look.webp)

One tap sets the film, the lens and the print. A slider makes the look weaker or stronger, from your photo at 0% to a print with more of everything. Some looks are fresh from the lab, others have dust, folds or a tear, and each tap on a look makes another print with marks of its own. The other tabs change any part of it, in the order in which light passes them: the photo, the lens, the film, the print, and the table it lies on. A dot marks what you changed since you chose the look, and one tap on its arrow takes that back. **Clean** leaves the photo as it is.

## The print

### In the light of a lamp

![The same corner of a print on eight materials, enlarged. Gloss, Cinema, Matte and Fibre have a clean cut edge with a rubbed spot, dust and a few hairs. Platinum has a soft, ragged edge and a gently bent corner. Cotton and linen have a fringe, and wool a soft edge. Each throws a shadow to the lower right](docs/readme/lamp-corners.webp)

Every print lies beside a warm lamp. The light rakes over the surface, corners lift off the table, and there is some dust. The print looks as if it has been carried around for a while. How that shows depends on the material:

- **Gloss** mirrors the window and shows every fine scratch. **Cinema** breaks the reflection up with its pebbles, and **Matte** hides most of it.
- **Fibre** never dries flat, and its coating cracks where a corner was bent.
- **Platinum** has no coating to scratch, only soft rag paper.
- **Cotton**, **linen** and **wool** don't scratch or keep a bent corner. Dust sinks between the threads, and hairs cling to wool.

None of it is a picture laid over yours. It is generated for each photo, so no two prints have the same dust, scratches or corners. Tap the look again for others. **Dust & scratches** goes from none to a print that was forgotten in the attic.

### Paper

![The same door and wall on four papers, enlarged. Gloss is smooth, with a faint reflection in its black. Cinema has fine pebbles. Matte has a finer grain and a greyer black. Platinum is brown and soft](docs/readme/paper-surfaces.webp)

- **Gloss**, **Cinema** and **Matte**: colour papers, from polished to dull.
- **Fibre**: black-and-white paper, from soft to hard.
- **Platinum**: a metal print on rag paper, brushed on by hand. Palladium makes it browner.

### Cloth

![The same edge of an awning on three fabrics, enlarged. Cotton is an even grid. Linen has thick and thin threads. Wool is a felt of short, curly fibres](docs/readme/cloth-weaves.webp)

- **Cotton**: fine and even.
- **Linen**: thick and thin threads, with flecks of straw.
- **Wool**: a felt of short, curly fibres in slightly different colours.

The app weaves the cloth thread by thread, a little differently for each photo, and the ink runs along the threads. **Wrinkles** go from ironed flat to crumpled.

### Borders, folds and tears

![Four tears, enlarged. Fibre paper splits along a ragged line, platinum shows its pulp, linen parts along its threads, and wool pulls apart softly](docs/readme/tears-in-light.webp)

The **Border** shows the whole sheet on the table. Make it wider or narrower, or turn it off, and give the table any colour. Fibre can have the black line of a filed negative carrier, and platinum its brush strokes.

**Fold** a print in half, into quarters or across a corner, from a fresh crease to a worn split. **Tear** a print with a border in up to four places. If you don't like where it tore, move the slider again.

## The film

![Eight crops of a blue shutter and a white wall. Top: the photo, then Portra 400 on Super 16, 35 mm and 120, with finer grain each time. Bottom: Ektar 100, Gold 200, Vision3 500T and T-Max P3200 on 35 mm](docs/readme/grain.webp)

<p align="center"><sub>Enlarged. Top: the photo, then one film on three negative sizes. Bottom: four films on 35 mm.</sub></p>

There are eleven films:

- **Colour:** Portra 160, 400 and 800, Ektar 100, Gold 200, UltraMax 400, Vision3 500T, and Superia X-TRA 400.
- **Black and white:** Tri-X 400, T-Max 400 and T-Max P3200, with colour filters.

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

You need a 64-bit ARM phone with **Android 16 or later** and **Vulkan 1.3**. Download the APK from the [latest release](https://github.com/mir/grainlegit/releases/latest), open it on the phone and allow the installation.

Updates keep your edits and all their settings. An update that improves the film, the papers or the lens also changes how older edits look when you open them. Photos that you saved stay as they are.

The app has been tested only on the Xiaomi 17 Ultra (Snapdragon 8 Elite Gen 5). TalkBack doesn't work yet.

## How real is it?

The strength of the grain, the curves of the papers and the chemistry of platinum follow published measurements where there are any. The rest is estimated or tuned by eye, including the lamp, the dust, the edges, folds and tears, and much of the cloth. [How Grainlegit works](docs/HOW-IT-WORKS.md) explains each step and says [what is real and what isn't](docs/HOW-IT-WORKS.md#what-is-real-and-what-isnt).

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
