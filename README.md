<div align="center">

<img src="docs/readme/icon-512.png" width="112" alt="Grainlegit app icon: the name in cream serif type on grainy olive">

# Grainlegit

**A film darkroom for Android, simulated from the dye clouds of the negative to the sheen of the paper.**

[![Latest release](https://img.shields.io/github/v/release/mir/grainlegit?label=release&color=5a6b2f)](https://github.com/mir/grainlegit/releases/latest)
![Android 16+](https://img.shields.io/badge/Android-16%2B-5a6b2f)
![Rust and WGSL](https://img.shields.io/badge/Rust_+_WGSL-100%25_native-5a6b2f)
[![MIT license](https://img.shields.io/badge/license-MIT-5a6b2f)](LICENSE)

[**Download the APK**](https://github.com/mir/grainlegit/releases/latest) · [Looks](#twenty-two-looks) · [How grain works](#where-grain-comes-from) · [The lens](#a-lens-with-flaws) · [The print](#a-print-on-real-paper) · [Silver](#silver-that-stays) · [Platinum and cyanotype](#prints-made-with-iron) · [Build it](#for-developers)

</div>

![One picture of a village market cut into six strips, each with a different look: Natural, Golden, Vivid, Cinema, Classic and Blueprint](docs/readme/hero.webp)

Most film apps tint your photo and lay a noise texture over it. Grainlegit puts it through the steps of a real film photo: a lens, a negative, an enlarger and a sheet of paper. The grain isn't added to the picture. **The picture is made of it.**

- **Grain that behaves like grain.** It gets coarser on a smaller negative, changes with exposure, and differs in each colour layer.
- **Eleven films.** Eight colour and three black-and-white, fitted to scans and datasheets where they exist.
- **Paper that behaves like paper.** The negative is printed by the light of an enlarger. The sheet has its own dyes, grain, texture and gloss.
- **Chemistry, not filters.** Push the film, skip the bleach, or print in platinum and Prussian blue. Each follows published measurements as far as they go, and this page says where they end.
- **Live.** Everything runs on the phone's GPU and follows your finger.
- **Private.** The app has no internet permission, so it can't upload your photos.
- **Small.** The download is about 8 MB, with no account and no ads.

<p align="center">
  <img src="docs/readme/screen-looks.webp" width="24%" alt="The Looks tab: a strength slider above a row of previews, with Golden selected">
  <img src="docs/readme/screen-stocks.webp" width="24%" alt="The film stock picker with large previews of Kodak Gold 200 and Ektar 100">
  <img src="docs/readme/screen-lens.webp" width="24%" alt="The Lens tab at f/1.4 with vignette, glow, haze and softness">
  <img src="docs/readme/screen-print.webp" width="24%" alt="The Print tab on Warm paper with tone, texture, surface, grain and print size">
  <br>
  <sub>Looks, film stocks, lens and print. The controls are panes of glass that bend and blur the photo behind them.</sub>
</p>

## The path of a photo

<p align="center">
  <b>Photo</b> → Adjust → Lens → Negative → Grain → Enlarger → Paper → <b>JPEG</b>
</p>

The order matters, and it is the order of a real camera and darkroom. The lens blurs the light *before* it reaches the film, so grain stays crisp in a soft corner. The paper comes *after* the grain, so the grain is printed with the picture and fades with it.

You can also skip the darkroom. Without a paper, the negative is scanned, for a clean picture from pure black to pure white.

The preview and the full-size export use the same renderer and the same clouds. What you see is what you save.

## Twenty-two looks

![A sheet with the same picture in all twenty-two looks, from Clean and Natural to Blueprint and Tannin](docs/readme/looks.webp)

A look is a film, a lens and a print in one tap. It leaves your crop and adjustments alone, and nothing about it is locked: open the other tabs and change any part.

One slider sets its strength, from 0 to 150%. It doesn't fade between two pictures. It moves the settings behind the look, each in proportion to how much the look changes it. Settings that you changed yourself stay where you put them.

New photos open with **Clean**, which leaves them as they are, with no grain and no print. **Natural** is Portra 400 on soft paper.

## Film

![Eight crops of a blue shutter and a white wall. Top: the photo, then Portra 400 on Super 16, 35 mm and 120, with finer grain each time. Bottom: Ektar 100, Gold 200, Vision3 500T and T-Max P3200 on 35 mm](docs/readme/grain.webp)

<p align="center"><sub>Small parts of a 25-megapixel picture, enlarged. Top: the same film on three negative sizes. Bottom: four films on 35 mm.</sub></p>

| Film | Where the strength of its grain comes from |
| --- | --- |
| **Kodak Ektar 100** | Measured on two film scans |
| **Kodak Gold 200** | Measured on raw captures of negatives |
| **Kodak Vision3 500T** | Kodak's granularity curves |
| **Fujicolor Superia X-TRA 400** | Fujifilm's published granularity |
| **Kodak Portra 160, 400, 800** and **UltraMax 400** | Estimated from Kodak's Print Grain Index |
| **Kodak Tri-X 400**, **T-Max 400**, **T-Max P3200** | Kodak's published granularity |

The [calibration notes](profiles/grain-calibration.md) have the numbers, sources and method.

<details>
<summary><b>Every film control</b></summary>
<br>

| Control | What it does |
| --- | --- |
| **✦ Auto grain** | Picks a grain size that is just visible at your photo's size. |
| **Stock** | The film. Its strength runs from neutral at 0× through the real film at 1× to an exaggerated one. |
| **Format** | Super 16, 110, 35 mm, 120, 4×5 or 8×10. Smaller negatives show bigger grain. |
| **Filter** | A colour filter in front of black-and-white film. |
| **Exposure** | Over- or underexposes the negative. |
| **Development** | [Push](#pushing-the-film) for more contrast and grain, or pull for a softer picture. |
| **Amount**, **Size**, **Strength** | How much grain there is, how coarse it is, and how much contrast it has. |
| **Tone** | Moves grain into the shadows or the highlights. |
| **Colour** | From neutral grain to red, green and blue speckle. |
| **Dye per cloud**, **Coarse fraction** | Harsher, clumpier grain at the same density. |
| **Red / Green / Blue size** | Grain size in each colour layer, for example for grainier skies. |

</details>

### Black and white, with filters

![A market stall on Tri-X 400 without a filter, with a red filter that makes the tomatoes almost white, and with a green filter that makes them almost black](docs/readme/filters.webp)

A coloured filter lets its own colour through and holds back the others. A red one turns tomatoes pale and blue skies dark. A green one does the opposite to the tomatoes and lightens leaves. Yellow and orange are the milder choices for skies.

### Pushing the film

Film that stays in the developer for longer gets more contrast and coarser grain. Photographers do that on purpose when there is little light, and call it pushing. **Development** goes two stops either way.

<p align="center">
  <img src="docs/readme/film-measured.webp" width="640" alt="Two charts. Left: contrast by development. The lines of the app pass the dots measured on Portra 800 and Tri-X, about 1.2 times at one stop and 1.3 times at two. Right: the seven curves of a silver paper, from the gentle grade 00 to the steep grade 5">
</p>

The effect is smaller than its reputation. Kodak's own curves for Portra 800 get about 1.2 times as steep with a push of one stop, and 1.3 times with two. Tri-X gets 1.27 times as steep with two. The other films borrow these numbers. The chart on the right belongs to the [paper](#a-print-on-real-paper).

## Where grain comes from

Film doesn't have pixels. To see what it has, follow the light into a strip of colour negative.

<p align="center">
  <img src="docs/readme/film-layers.webp" width="640" alt="Colour film from the side: a blue-sensitive layer that makes yellow dye, a green-sensitive layer that makes magenta dye and a red-sensitive layer that makes cyan dye, on a clear plastic base. Each has large crystals above small ones">
</p>

Three groups of layers record blue, green and red light. Each is full of silver halide crystals, most of them about 0.2 to 2 thousandths of a millimetre across.

<p align="center">
  <img src="docs/readme/film-stages.webp" width="640" alt="The same patch of film in four stages: scattered crystals, some marked by light, the marked ones turned to black silver inside magenta clouds, and finally only the clouds">
</p>

1. **Crystals** land at random when the film is coated, in many sizes.
2. **Exposure** marks some of them. As few as four silver atoms are enough. Big crystals catch more light, so they are marked more often.
3. **Development** turns the marked crystals into silver, and a small cloud of dye forms around each.
4. **Bleach and fix** wash the silver away. Only the dye clouds stay, unless someone [skips the bleach](#silver-that-stays).

So a colour photo on film is a pile of tiny, soft, randomly placed clouds. One cloud is usually too small to see. What you notice is that they are **scattered unevenly**.

<p align="center">
  <img src="docs/readme/why-grain.webp" width="640" alt="Evenly spaced clouds look like a flat tone from further away. The same number scattered at random looks grainy">
</p>

Think of rain on paving stones. Every stone gets about the same amount, but never the same number of drops. The fewer the drops, the more the luck shows: 100 clouds in a patch typically vary by about 10%, and 10,000 by about 1%.

That one idea explains most of what photographers know about grain:

- **Fast film is grainier.** It needs big crystals to work in low light, so fewer of them make up the picture.
- **Small negatives are grainier.** They are enlarged more, and their clouds with them.
- **Underexposed negatives are grainier.** They rely on the few big crystals that caught enough light.

<p align="center">
  <img src="docs/readme/film-formats.webp" width="640" alt="Super 16, 35 mm and 120 frames drawn to scale. For the same 30 cm wide print they are enlarged 24, 8.3 and 5.4 times">
</p>

### What the app does with it

<p align="center">
  <img src="docs/readme/app-grain.webp" width="640" alt="A drawn sunset in four steps: the photo, its negative, a close-up of random cyan, magenta and yellow clouds, and the finished scan">
  <br>
  <sub>The clouds and the grain are enlarged here so that you can see them.</sub>
</p>

1. **Expose.** The film's tone curves turn the light of each pixel into a dye density for each layer. If your photo has an HDR gain map, a lower exposure brings back the highlights it holds.
2. **Develop.** A layer that forms a lot of dye holds back its neighbours, as in real film. Colours get purer and edges a little crisper.
3. **Scatter.** The app works out how many clouds that density needs and draws a random count at every point. The mix shifts from large clouds to small ones as exposure rises. A mid-grey pixel of a 24-megapixel photo on 35 mm Portra 400 holds dozens of overlapping clouds in each layer.
4. **Shine light through it.** It adds up the clouds and works out how much light gets through. A scan inverts that. A [print](#a-print-on-real-paper) lets it expose the paper.

Clouds are measured in thousandths of a millimetre on the film, not in pixels. That is why **Format** changes the grain as it would in a camera.

## A lens with flaws

![The same picture at f/5.6, f/2.8 and f/1.4. The corners get darker and softer as the aperture opens](docs/readme/lens.webp)

A perfect lens sends all the light from one point of the scene to one point on the film. Old lenses let some of it go astray, most of all wide open. Drag **Aperture** from f/5.6 towards f/1.4 to bring the flaws in together, then adjust each one.

<p align="center">
  <img src="docs/readme/lens-character.webp" width="640" alt="Four sketches: the lens barrel blocks slanted light, haze and reflections scatter light, rays through the edge of the glass miss the focus, and stray white light makes colours paler">
</p>

| Control | What it imitates |
| --- | --- |
| **Vignette** | The barrel blocks light that enters at a slant, so corners get darker. |
| **Glow** | Light scatters close to bright areas and forms a halo in their colour. |
| **Haze** | Stray light spreads over the whole picture and lifts the blacks. It comes from the scene, so a bright sky washes out shadows and a night street stays dark. |
| **Softness** | Rays from the edge of the glass miss the focus. Corners blur most. |
| **Edge saturation**, **Edge warmth** | Change colour towards the edges. |
| **Ghosts** | Faint discs opposite the brightest highlight. They start at zero and appear only wider than f/2.8. |

At f/5.6 the default lens is completely clean.

## A print on real paper

![The same corner of an awning on four papers, enlarged. Gloss is smooth with a deep black. Soft has the pebbles of a lustre paper. Matte has a much finer grain and a grey black. Platinum is soft and warm, and shows its cotton fibres](docs/readme/papers.webp)

<p align="center"><sub>A piece of a 25 cm print about 13 mm wide. The blacks are different because the surfaces are.</sub></p>

A screen makes black by switching off. Paper can't. Its deepest black still mirrors some of the light in the room, its white is only as bright as the sheet, and light wanders around inside it. Those small losses are much of what makes a print feel like an object, so the app follows the light through all of them:

<p align="center">
  <img src="docs/readme/print-stages.webp" width="640" alt="Four sketches: an enlarger shines through a grainy negative onto a paper with three layers; the curve of the paper is gentle in the highlights, steep in the middle and level in the blacks; light crosses the dyes, scatters in the white base and comes back, some of it after a bounce; a polished surface mirrors the lamp away from the eye and a rough one partly into it">
</p>

1. **The enlarger** shines a halogen lamp through the negative, grain and all. Each wavelength passes the orange mask and the dyes of Kodak Portra 400, and exposes the layers of the paper that are sensitive to it.
2. **The paper develops.** Every layer turns its light into dye, or silver, along the curve of a real paper: gentle in the highlights, steep in the middle, and level in the blacks. Colour papers follow Kodak Portra Endura, with a curve for each layer, and silver papers the seven grades of Ilford Multigrade FB Classic. It has a grain of its own, far finer than the film's.
3. **Light falls on the print.** It passes the dyes, scatters in the white base, and passes them again on its way out. Some of it bounces inside the gelatin and makes another round. That makes colours deeper than on film, and fine detail a little softer.
4. **The surface mirrors the lamp.** A polished sheet sends the reflection away from you, so its black is deep. A rough one sends some of it everywhere, so its black is grey. The relief of the paper shows as faint glints, most of all in the shadows.

### How the sheet is made

The texture isn't an image laid over the photo. Each print gets a sheet of its own, made in the steps of a paper mill:

1. **Fibres settle.** Cotton fibres fall at random places and angles.
2. **The sheet is pressed.** Felt leaves its pattern in it, and the press flattens what stands out.
3. **It is coated.** On colour paper, plastic fills the gaps and a roller stamps the surface. On fibre paper, baryta fills them, and the gelatin ripples as it dries. For platinum and cyanotype, a brush spreads the solution on the bare sheet, and thirstier parts take up more.

What is too fine to see at your zoom still counts: it makes the surface duller by just as much.

| Papers | |
| --- | --- |
| **Soft**, **Warm**, **Gloss**, **Matte**, **Cinema** | Colour papers with different tints, contrast and surfaces |
| **Silver** | A colour paper that [keeps its silver](#silver-that-stays): harder and paler |
| **Fibre**, **Warm fibre** | Black-and-white silver paper with a slight sheen |
| **Platinum**, **Cyanotype** | [Made with iron and sunlight](#prints-made-with-iron) instead of silver. The image lies in the fibres of a rag paper: matte, soft and textured |

| Control | What it does |
| --- | --- |
| **Paper** | The sheet. Its strength goes from the bare scan to 150%. |
| **Contrast** | The grade of the paper. On **Fibre** and **Warm fibre** it goes from 00 over 2 in the middle to 5. Middle grey stays where it is. |
| **Bleach bypass** | For colour papers: how much of the silver stays in the print. |
| **Brightness** | How long the enlarger's lamp is on. Less light makes a brighter print. |
| **Blacks** | From deep to faded. |
| **Tone** | From cool to warm, like the colour filters of an enlarger. |
| **Press** | For platinum and cyanotype: from smooth, between hot plates, to rough. |
| **Brushwork** | For platinum and cyanotype: how much the patches and strokes of the coating show. |
| **Texture** | How strong the relief of the sheet is. |
| **Surface** | From matte to polished. |
| **Grain** | The paper's own grain. At normal print sizes you will hardly see it, as in real life. |
| **Print size** | From 10 cm to 1 m. On a small print, the paper's texture and blur are larger next to the picture. On a large one, the picture is sharper. |

## Silver that stays

![The same picture three times on Cinema paper. From left to right more silver stays in it: the shadows get blacker, the contrast rises and the colours turn paler, while the white wall stays the same](docs/readme/silver.webp)

A colour print makes its picture twice: once in silver, and once in dye around it. The bleach then removes the silver. Skip it, and a black-and-white picture stays on top of the colour one. Film labs have sold this look to cinemas for decades as *bleach bypass*.

<p align="center">
  <img src="docs/readme/silver-stages.webp" width="640" alt="Two sketches. Left: three layers of a colour paper with clouds of dye, and the same layers with black grains of silver inside the clouds. Right: silver adds almost no density in white, and most in black">
</p>

**Bleach bypass** sets how much silver stays. Silver is neutral, so it adds density without adding colour. The print gets less light to make up for it, which keeps middle grey and leaves the dyes with less to do. That is why the colours turn pale.

The amount comes from the lab Deluxe, which published how much silver its processes leave in the deepest black of a cinema print: with a full bypass, 0.44 of density for each 1.0 of dye. Nobody seems to have measured it for paper, so there it is an estimate.

## Prints made with iron

![Six prints of a village market. Top: platinum in warm greys, palladium a little browner, and palladium on dry paper, browner still. Bottom: a cyanotype in deep blue, one whose darkest parts stayed pale, and one toned blue-black in tannin](docs/readme/iron.webp)

Platinum prints and cyanotypes are older than film. They have no crystals and no layers: just paper soaked with an iron salt, and sunlight. A curve borrowed from colour paper can't look like them, so the app simulates their chemistry instead.

<p align="center">
  <img src="docs/readme/iron-stages.webp" width="640" alt="Four sketches: ultraviolet light shines through a negative onto paper coated with an iron salt; light turns iron(III) into iron(II), which makes platinum metal or Prussian blue; in a shadow the image is dense at the top of the coating and blocks the light, in a highlight the light goes deep; the curves of platinum, palladium and cyanotype rise more slowly than that of colour paper">
</p>

1. **The paper lies under the negative, in ultraviolet light.** It needs far more light than an enlarger has, so the negative is copied to the size of the print first. The copy gets just the contrast that the paper needs.
2. **Light changes the iron, and the iron makes the image.** Iron(III) becomes iron(II), which turns a salt of platinum or palladium into fine metal, or makes the pigment Prussian blue.
3. **The image shades itself.** It forms while the light is still on, first at the top of the coating. Where it is dark, less light reaches the iron below, so shadows slow down while highlights catch up.
4. **That gives a long scale.** Colour paper goes from white to black over about 17 times more light. Platinum takes about 40 times, palladium and cyanotype about 140.

The coating also soaks into the fibres unevenly. A little light always comes back from between them, which keeps the blacks soft and the blues from looking like ink.

| Control | What it does |
| --- | --- |
| **Palladium** | From pure platinum to pure palladium, which is softer and a little browner. |
| **Humidity** | How damp the platinum paper is under the light. In dry paper the metal grains stay tiny and look brown, and most of them form only in the developer. In damp paper they grow large and neutral while the light is on, and shade more. |
| **Reversal** | For cyanotypes. Strong light turns the deepest blue into Prussian white. Air turns it blue again within a day, unless you keep some of it pale here. |
| **Tone** | Makes the metal warmer or cooler. Warming a cyanotype bathes it in tannin, which turns Prussian blue into iron tannate, the blue-black of old ink. That is the middle of the slider, and the **Tannin** look. Beyond it, the black turns brown, as it does with age or in strong tea. |

### How close it is

<p align="center">
  <img src="docs/readme/iron-measured.webp" width="640" alt="Two charts. Left: density by exposure for cyanotype, platinum and palladium, where measured dots lie on the simulated lines. Right: the exposure range of palladium and platinum rises with the humidity of the paper, and the lines pass close to the measured dots">
</p>

The chemist Mike Ware has printed step tablets with these processes and published how dark each step became. Six constants of the model, and the speed of each paper, were fitted to three of his curves. It stays within 0.035 of their density.

The chart on the right is the better test. From his figures for how much of the image forms in the light, the model works out how humidity changes the range of the paper. It lands within 0.2 log units of what he measured.

How far the blue bleaches in strong light comes from curves that T. Tomoda measured on blueprint paper in 1955. The colour of platinum agrees with instrument readings of the darkest parts of old prints, and that of tannin with a museum's measurements of dyed cotton.

The sources are his books [*Platinomicon*](https://www.mikeware.co.uk/downloads/Platinomicon.pdf) and [*Cyanomicon*](https://www.mikeware.co.uk/downloads/Cyanomicon.pdf).

## The rest of the editor

- **Adjust.** Exposure, brightness, highlights, shadows, whites, blacks, contrast, curves, white balance with a picker, saturation, vibrance and sharpening.
- **Crop with your fingers.** Pinch to zoom, twist to straighten and drag the photo under the crop. Perspective, flips and fixed ratios are there too.
- **Check your work.** Hold to compare with the original, pinch to 100%, undo and redo any step.
- **Move quickly.** Swipe to the next photo. In the gallery, hold and drag to pick several to share or delete.
- **Come back later.** Edited photos reopen with every setting and the same grain.
- **Save a copy** at full size to `Pictures/Grainlegit`, or **Replace original**, which keeps the date, place and camera details. Android asks first, and replacing can't be undone. Files saved with grain also store their film settings in the metadata.

<details>
<summary><b>Edits from older versions</b></summary>
<br>

They keep the look they were saved with. Tap **Update look** in the Print tab to print one on the current papers and with the current chemistry. If the film was pushed or pulled, the button is in the Film tab too. For edits from version 0.19 or earlier, it also switches to the current film and lens. Undo takes you back.

</details>

## How fast it is

Measured on a Xiaomi 17 Ultra with synthetic photos and simulated fingers, during the work on 0.23, 0.24 and 0.26 to 0.29:

| What | Result |
| --- | --- |
| Most sliders | 120 frames per second |
| The simulated print, on Soft paper | 0.8 ms of GPU time per frame |
| The Reversal slider, on Cyanotype | 120 frames per second, with 1.7 ms of GPU time per frame for the print |
| The Print size slider on Platinum, which makes a new sheet of fibres at each step | about 60 frames per second, with 9 ms of GPU time per frame for the print |
| Saving a 19.5 MP photo on Platinum | 1.8 s |
| Strength of a look, which forms new grain at each step | about 97 frames per second |
| Exact grain after you tap a look | 21–32 ms |
| Final grain after you let go of a slider | about 0.14 s |
| First render of an opened 50 MP photo | 17–22 ms |

While a slider moves, the app develops the grain it already has. When the picture stops changing, it renders the exact result.

## What is real and what isn't

Grainlegit takes the physics seriously, but it is a model. Here is where it stops:

- **It starts at the dye clouds.** It doesn't simulate the crystals of the film or the chemistry that leads to them.
- **Grain strength has the best evidence.** Cloud sizes, and most tones and colours, are estimates. How grain changes with exposure follows Kodak's curves for Vision3 500T, and the other films borrow their shape.
- **Deep shadows have less grain than Kodak measured.** The full amount would look like noise in a scan this open.
- **Push is measured on two films, and pull on one.** Portra 800 stands in for all colour films, and Tri-X for all black-and-white ones. Pulled colour film mirrors the push.
- **The papers share two sets of measurements.** Colour papers have the curves, dyes and colour sensitivity of Kodak's charts for Portra Endura, and silver papers the curves of Ilford's data sheet. All colour films print with the dyes of Portra 400. The tint, surface and scatter of each paper were tuned by eye, and so were the contrast of the colour papers and the filters.
- **The sheets follow the steps of a paper mill, not its physics.** Fibres are as wide as real cotton, and the relief is as high as that of measured photographic papers. Which paper gets which relief, and how unevenly a brush coats, are estimates.
- **Bleach bypass borrows from cinema film.** Its amount is measured there, but not on paper, and its grain is a guess.
- **There is no cross-processing.** We found no measurements of slide film in the wrong developer, so it would only be a filter.
- **Platinum and cyanotype follow their chemistry, but not all of it is measured.** The browns in the middle tones come from photographs of step tablets, and the reversal from another kind of blueprint paper. Prussian blue has the colour of a measured watercolour. Substances don't move between neighbouring points of the paper.
- **Yellow-greens turn golden in the highlights.** Red and green both reach the flat end of the paper's curve there. Other colour couplers in the film would hardly change it: the best we found turned the average error from 7.9° of hue to 7.3°, and made all colours paler. Clean avoids it.

## Install

1. Download the APK from the [latest release](https://github.com/mir/grainlegit/releases/latest).
2. Open it on your phone and allow the installation. It updates an earlier version and keeps your edits.

You need a 64-bit ARM phone with **Android 16 or later** and **Vulkan 1.3**. The app is tuned for Snapdragon 8 Elite Gen 5 and has been tested only on the Xiaomi 17 Ultra. TalkBack doesn't work yet.

## For developers

The app is all Rust, with no Java, Kotlin, Gradle or UI framework. The interface and the film run as WGSL shaders on one `wgpu` device.

| Path | What is there |
| --- | --- |
| [`renderer/`](renderer) | Film, lens, grain, enlarger and paper. Knows nothing of the app. |
| [`app/`](app) | Interface, gallery, export and Android packaging. |
| [`profiles/`](profiles) | The films' parameters and how they were calibrated. |
| [`scripts/`](scripts) | Build, release, and tools that fit and measure the films. |

```sh
cargo test --locked      # on a Mac, runs the whole editor without a phone
scripts/android setup    # Android SDK, NDK and Rust target, once
scripts/android run      # build, install and launch a test version
```

[Developing Grainlegit](docs/DEVELOPMENT.md) covers the architecture, the film model's versions and releases.

## License

[MIT](LICENSE) covers the original code and documentation. The starting files came from the Filmgrain project in `album-turkey` at base commit `23c65d1`. Scans, datasets and manufacturers' documents stay at their sources, linked from the calibration notes. Third-party notices ship with each release.

Kodak, Portra, Ektar, Fujicolor and the other film names belong to their owners, who have no part in this project. The market picture on this page is a generated test image, rendered by the app's own engine.
