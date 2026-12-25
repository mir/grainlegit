# Developing Grainlegit

This page covers building, testing and releasing Grainlegit. For what the app does, see the [README](../README.md).

The [original plan](../PLAN.md) records the goals and performance targets from when the app was in Kotlin.

## Repository layout

One Cargo workspace with two crates:

| Path | Purpose |
| --- | --- |
| `app/` | The editor: interface, gallery, export and Android packaging. |
| `renderer/` | Develops photos on the GPU: film settings, `wgpu` pipelines and WGSL shaders. Knows nothing of the app. |
| `profiles/` | Emulsion parameters read by the renderer, with [calibration sources and method](../profiles/grain-calibration.md) |
| `scripts/` | Setup, build, install and release, and tools for film models and measurements. |

### How a frame is made

1. `app/src/android/mod.rs` has the main thread. It passes touches to `Ui` (`app/src/ui/`), which changes its `State` and lays out a `Scene`, once for each refresh of the display (`frames.rs`). A scene is plain data.
2. `app/src/android/gpu.rs` has the GPU thread. It takes the latest scene and has `Engine` (`app/src/engine.rs`) develop the photo, if the edit or view changed, and paint the controls.
3. `Engine` asks `Film` (`renderer/src/film.rs`), the entry to the renderer. `Pipeline` takes an image through the stages: `source` (geometry), the adjustments, `lens`, `develop` (the density of the film), `plate` (the grain), and then either the scan or the print (`printer`, with the physics in `darkroom`).

While a slider moves, `Pipeline::encode_live` develops the last exact grain again. A new scene interrupts an exact render, so touches never wait for one.

A stage keeps its last result in a `Memo` (`renderer/src/memo.rs`), under a key of its settings and the version of what it read. If one stage runs again, so does everything after it. The one exception is the grain in `encode_live`, which stands in for grain that is almost right.

Film model 1 has its own code in `renderer/src/pipeline/legacy.rs`, so that work on the current model cannot change it.

Compiled shaders stay in `compiled-shaders` in the app's files. Without that file, a launch takes about 0.2 s longer.

`app/src/android/app.rs` opens and saves photos, and gives slow work to other threads. They answer with `News`. Only `app/src/android/` needs a phone. Everything else also runs in the tests on macOS.

## Build and run on Android

The app is all Rust, without Java, Kotlin, Gradle or a UI framework. Its `Ui` turns touches into a `Scene`, which is plain data, and its `Engine` develops the photo and draws the scene with the same `wgpu` device. Android features such as the photo library come through JNI.

Install a JDK (17 or 21) for the SDK's tools, `rustup`, and Android SDK Command-line Tools (latest). Set `ANDROID_HOME` if your SDK is outside `~/Library/Android/sdk` on macOS or `~/Android/Sdk` on Linux.

```sh
scripts/android setup                 # API 36 SDK, pinned NDK, build tools, adb, and Rust Android target
scripts/android build                 # target/apk/grainlegit-test.apk
scripts/android run                   # build, install and launch "Grainlegit Test", beside the released app
scripts/android release OUTPUT_APK    # dev.grainlegit.editor, signed with the release key
scripts/android devices               # check that adb sees the phone
scripts/android logs                  # frame times and errors
```

Set `GRAINLEGIT_APP_ID` and `GRAINLEGIT_APP_NAME` for another test build. A test build also opens `photo.jpg` from its external files folder.

Versions before 0.22 were written in Kotlin. The app takes over their recent edits, so it keeps their app id, launcher name and edit format.

NativeActivity gives screen readers nothing to read, so TalkBack does not work.

The first device target is the Xiaomi 17 Ultra. Enable USB debugging, connect the phone, and accept its debugging prompt. Open a photo and pinch out for a source-pixel crop or pinch in to see the full frame. Hold the compare icon in the top bar to see the original.

The app saves recent edits and their seeds locally and leaves the original intact unless you replace it. Tap the save icon, then **Save a copy** to save a JPEG to `Pictures/Grainlegit` or **Replace original** to overwrite the photo. The Vulkan renderer applies geometry to both the preview and padded export tiles. The exporter stages the final RGB rows in the app cache before encoding. Allow approximately three bytes of temporary disk space per output pixel, plus space for the JPEG. Cancelled exports remove their temporary files and any unpublished MediaStore entry.

`scripts/android release` signs with `release.p12` and `release.pass` from `${XDG_CONFIG_HOME:-$HOME/.config}/grainlegit`. Override the paths with `GRAINLEGIT_RELEASE_KEYSTORE` and `GRAINLEGIT_RELEASE_PASSWORD_FILE`. Raise `versionCode` and `versionName` in `app/AndroidManifest.xml` first.

Use `scripts/android logs` for the adapter and frame intervals. The film times end at GPU completion. For the GPU time of each stage, run `adb shell setprop debug.grainlegit.stages 1` and start the app again. Collect an Android FrameTimeline/Perfetto trace for input-to-display measurements. Run the WGSL direct-scan, optical-print, and tile parity checks on macOS with `cargo test --locked --package grainlegit-renderer`.

To reproduce the slider measurements on macOS, run `uv run --python 3.14 scripts/measure-renderer.py`. It renders a control chart through the same WGSL pipeline and saves the source chart, response diagrams, and CSV under `local/android-testing/`.

### Looks and papers

`app/src/looks.rs` lists the looks, and `renderer/src/paper.rs` the papers. Saved edits hold every setting, so changing a look does not change them. They hold its name only for its slider.

The slider of a look changes the settings themselves, from `weakest` at 0% to the look at 100%, and as far again up to 150%. Settings that were changed by hand since the look was chosen stay. The renderer's settings hold places in the lists of papers and filters, so only append to those. An edit without a `paper` has none, so older edits don't change.

`renderer/src/darkroom.rs` has the physics of a print, as tables for `shaders/print.wgsl`, and `printer.rs` runs it. Exact and live renders both end in the density of the negative, and share the print from there:

1. The enlarger's light passes the negative. A matrix has what each layer of the paper sees, from the spectra of the lamp, the film's dyes and the paper, after the orange mask. Since film model 6, a 3D table (`enlarger.rs`) adds what no matrix can say: a layer sees more of the wrong dye the denser its own one is.
2. The light blurs in the enlarger's lens and the emulsion.
3. Each layer follows the paper's curve. Exposure is set like a test strip: middle grey lands on `grey`, and clear film gives `black`. Silver papers have a curve for each grade instead (`GRADES`), read off Ilford's data sheet for Multigrade FB Classic, and Contrast moves between them. The film then has a fixed contrast, and need not reach the black. Since film model 6, colour papers have a curve for each layer. With `paper_silver`, the shader adds neutral density in proportion to the mean of the three dyes, and the exposure makes up for it at middle grey.
4. The paper's grain follows Selwyn's law, so it depends on the size of a pixel on the print.
5. Viewing light scatters in the base between its two ways through the dyes.
6. A 3D table has the colour of every mix of dyes, from their spectra and the reflections inside the gelatin (Williams and Clapper, 1953).
7. The surface shades the picture and mirrors a lamp at 45°. Texture that falls between the pixels counts as roughness. Since film model 6, the texture comes from `mill.rs`.

Platinum and cyanotype replace step 3 and the table of step 6. `renderer/src/iron.rs` solves the exposure of their coating in 16 slabs, by the Beer–Lambert law and first-order kinetics, and gives the image for every dose. The result depends only on the dose of a point, so it fits the same curve table, and the shader does not know about it. The channels of the curves then hold the substances of `Sheet::inks` instead of three layers: metal or Prussian blue, its brown form, and iron tannate, and `iron_dyes` has their colours. `IronPrint` picks the contrast of the copy negative and the exposure.

The constants marked as fitted were fitted together to figure 11.3 of Mike Ware's [Platinomicon](https://www.mikeware.co.uk/downloads/Platinomicon.pdf) (2017) and figure 7.1 of his [Cyanomicon](https://www.mikeware.co.uk/downloads/Cyanomicon.pdf) (2020), acid developed. The tests hold points read off both. Table 7.1 of the Platinomicon gave the share of the image that forms in the light at each humidity, and its exposure ranges check the result. The spectrum of Prussian blue is a band at 700 nm on a constant, chosen to give the colour that [Bailão](https://ijcs.ro/public/IJCS-14-30-Bailao.pdf) (2014) measured on watercolour.

Film model 5 took these from other sources:

- **Reversal.** T. Tomoda's curves of blueprint paper during and after the exposure (1955). A fit to them leaves 31% of the blue when all the iron is used. `BLUE` keeps that share, and was then fitted to Ware's curve again.
- **Metal.** The red step and the share of brown particles were fitted to photographs of step tablets by the National Gallery of Art. The blacks agree with readings by Lewis and Koseki: L* 28, a* 1.8, b* 4.1.
- **Iron tannate.** Dyed cotton at L* 35.7, a* 0.7, b* −4.3, which moved by +3.0 in a* and +13.2 in b* as it aged.
- **Push.** The curves of Kodak Portra 800 (E-4040) and Tri-X 400 (F-4017), as slopes over middle grey. The constants are `COLOUR_PUSH` and `SILVER_PUSH` in `emulsion.rs`.
- **Bleach bypass.** Infrared densities that Deluxe published ([Film Atlas](https://www.filmatlas.com/entry/622)), over the dye density of Kodak's print film 2383.

`mill.rs` turns the way a sheet was made (`Make` in `paper.rs`) into numbers for `shaders/mill.wgsl`, which draws the sheet under a view: its slope, how that shades it, and how much of a coating it took up. `Printer` keeps the sheet until the view, the seed, the print size, **Press**, **Brushwork** or something in `Making` change, so other sliders don't pay for it. Fibres and bumps have their mean over a pixel in closed form. `Sheet::slope` and `shown` are the mean squares of all slopes and of those that show, and the rest becomes roughness. The `from_afar` tests compare this with averages of sheets drawn at 4 µm. For platinum and cyanotype, `Sheet::uneven` is the part of the uneven coating that shows, and `iron_dyes` gets only the rest, so that none counts twice.

Cloth and leather have shaders of their own with the same output: `cloth.rs` with `shaders/cloth.wgsl`, and `hide.rs` with `shaders/hide.wgsl`. `Recipe` in `mill.rs` has the numbers for one of the three. They belong to film model 6, since they only add sheets.

- **Weave.** A thread is a ridge that shows where it lies on top. Both the ridge and the edges of where it shows have their mean over a pixel in closed form, so a weave finer than the pixels fades away. The `from_afar` tests also look for moiré. `squares` works out the slopes of a weave from the same formulas.
- **Yarn.** Thickness, dye and slubs belong to a thread and change along it. The thickness varies half as much as the mass that spinners measure: 30% for flax and 13% for cotton ([Qualitative and statistical analysis of cotton-flax blend yarn](https://pmc.ncbi.nlm.nih.gov/articles/PMC9389251)), and about 8% for raw silk.
- **Stretch.** `pulled` in `shaders/random.wgsl` moves the place on the sheet that a pixel shows, never the photo. Cloth also has a skew and a bow, and threads that stray by themselves (`strain` and `roam`). The amounts were chosen by eye, and are more than in the scans: the strongest waves of the pattern hold 0.23 of it in linen and 0.25 in cotton, against 0.39 and 0.52 there.
- **Threads from close by.** `Detail` in `cloth.rs` has the twisted fibres in each thread, the colour of threads and of single fibres, flecks of straw, and dark holes between threads with a soft shadow. Linen has all of it, cotton less, and silk and wool only ink and colour. In wool, each fibre of the nap has a colour of its own. `cloth.wgsl` also writes a second plate, `lay`, with the direction of the top thread, the way to its middle and its colour. With it, `threads.wgsl` runs the ink along the threads before the print is developed. Leather only writes the colour, for clouds in its tan. Paper uses `solid.wgsl`, in a module of its own, since even an unused branch changes how the GPU rounds old prints. All these amounts are estimates.
- **Calibration.** The spacings of linen and cotton, and the slopes and contrast of all cloth, come from the CC0 scans `rough_linen`, `stretch_poplin`, `crepe_satin` and `caban` of [Poly Haven](https://polyhaven.com/textures/fabric). None of them ships with the app. Prints of silk and cotton have about as much contrast as the scans, those of wool a sixth less, and those of linen a quarter less, since its darkest holes looked like a pattern.
- **Leather.** The number and size of the pores are those of calf in [JALCA 111](https://distantreader.org/stacks/journals-ojs/jalca/jalca-3700.pdf). Creases are the borders of random cells, rounded where they meet. The grain is tight in some parts and loose in others. Their sizes, and all the rest, were chosen by eye.
- **Making.** `Making` in `settings.rs` has the controls of the sheets, each relative to an ordinary one. `Cloth::made`, `Hide::made` and, for paper, `mill::sheet` turn them into a recipe. `making` in the app's `edit.rs` lists which sheet offers which, and `sheet_title` what the shared ones are called there. A control has to change its close-up clearly. Cloudiness, uneven rollers and the width of the brush did not, and are not offered.
- **No patterns that cloth does not have.** Check each material at pitches from 0.0175 to 0.235 mm, at both ends of its sliders. These gave false ones: a twill with as much weft as warp on top, whose steps look like zigzags; threads that all change at the same places, which makes square patches (each now starts elsewhere); shade around every thread that dives, which draws a maze (holes are now only where four threads meet); fibres with one length and one crimp; and random fields along the axes.
- **Close-ups.** In the list of papers, each preview has a square with its sheet from close by. `Film::close_up` prints an even tone at 0.0175 mm to a pixel, with the settings of the sheet but not those of the photo, and with twice the relief, which would hardly show at that size. The squares share layers of the thumbnails that the papers leave free, since a larger texture slows the first render down. While a finger moves a slider that changes the sheet, a larger close-up shows above it and is printed again for every frame. `close_up_pitch` in `app/src/ui/layout.rs` says how large a piece of the sheet each slider needs, and Ink bleed and Surface also get a dark part. All of them show the same place of the same sheet, chosen because slubs, pills and scars are near it. Sliders that do not change the sheet have a chart instead: `Subject` in `film.rs` draws grey steps, colours, enlarged grain, lines, a wall, lamps or a window, and `chart` in `layout.rs` picks one for each slider. The upper half has the slider at its usual value, and the lower half as it is now. Both go through the real film and print, but without the other tone settings (`Edit::alone`), which could wash the chart out. A fault of the lens that is gone at the present aperture is shown at f/1.4. The tests called `sliders_of_the_…_have_charts` expect every slider to change its chart.
- **Sheen.** `Paper::combed` stretches the sheen of silk across its warp, and `Paper::shine` dims that of loose fibres.

`print.wgsl` is compiled with `sheet.wgsl`, or with `early-sheet.wgsl` for film models 3 to 5.

The spectra and curves of `enlarger.rs` were read off the vector drawings in Kodak's E-4050 (Portra 400, January 2025) and E-4021 (Portra Endura, October 2003). E-4050 has only the sum of the three dyes. Three bell curves with uneven sides add up to it with an RMS error of 0.008.

Steps 2 and 5 are skipped where they are too small to show, which leaves one pass. They count towards `Edit::padding`.

Film models 1 and 2 print with a tone curve per channel instead, applied in both `read_scan` and the live shader. The print controls still use it for a scan without paper. `print_medium` is an older print that simulates the grain of a second emulsion. It can't follow a slider, and the app doesn't offer it.

For a photo whose pixels already contain an edit, use `Edit::plain()` with **Grain** at zero, not `Edit::default()`. The default is the look **Clean**, which gets grain as soon as a film is chosen.

### Film model versions

`film_model` in an edit names the film and lens model it was made with. Version 1 is the model of 0.19 and earlier, which reads `profiles/negatives-0.19.json`. Edits and exports without the field are version 1. New edits use `FILM_MODEL` from `renderer/src/settings.rs`, which is version 6. Versions 2 to 6 read `profiles/emulsions.json` and have the same film and lens, except that versions 5 and 6 have measured push development. Version 2 (up to 0.25) has papers that are only tone curves, and version 3 (0.26) prints platinum and cyanotype along the curve of a colour paper, and version 4 (0.27) has first guesses of their reversal and browns. Version 5 also has grades of silver paper and bleach bypass. `Settings::measured` is true from there on. Version 6 makes sheets as a paper mill does, and prints through the spectra of the film (`Settings::milled`). Versions 1 to 5 must keep rendering the same bytes, so saved edits don't change. A change that alters the look of version 6 after a release needs a new version.

`scripts/fit-film-model.py` writes the negatives of version 2 from the datasheets. See the [calibration notes](../profiles/grain-calibration.md).

To render photos with chosen edits on macOS, set `GRAINLEGIT_JOBS` to a JSON file and run `cargo test --locked --package grainlegit-renderer write_render_jobs`. The comment on that test in `renderer/src/pipeline_test.rs` describes the format.

## Test on macOS

```sh
cargo test --locked
```

The app tests drive the whole editor without a phone. Set `GRAINLEGIT_SCREENS` to a folder to get their screenshots.

The renderer tests run the WGSL pipelines on Metal through `wgpu` with synthetic inputs, and compare them against values from the original Metal reference renderer. They also cover geometry and grain continuity across tiles. Keep private test photos and local renders under `local/` or outside this repository.

## Dependency notices

Run `uv run --python 3.14 scripts/dependency-notices.py` to inventory the resolved Rust dependency licenses and collect Rust notice texts under `local/`. The encoder's sRGB ICC profile was generated with Little CMS.
