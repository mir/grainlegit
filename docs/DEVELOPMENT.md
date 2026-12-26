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

Compiled shaders stay in `compiled-shaders` in the app's files. Without that file, a launch takes about 0.3 s longer. The shaders for borders, folds and cloth are only compiled on another thread after the launch (`Printer::compile_ahead`), which then saves them too. Compiled on first use, they held up the first look by 1.5 s.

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

Use `scripts/android logs` for the adapter and frame intervals. The film times of moving frames are those of the CPU, which works a frame ahead of the GPU, unless the stages are measured too. For the GPU time of each stage, run `adb shell setprop debug.grainlegit.stages 1` and start the app again. Collect an Android FrameTimeline/Perfetto trace for input-to-display measurements. Run the WGSL direct-scan, optical-print, and tile parity checks on macOS with `cargo test --locked --package grainlegit-renderer`.

### Where the time goes

`scripts/perf` measures parts of the app, on the Mac and on the phone at once:

```sh
scripts/perf check                              # did anything get slower, or look different?
scripts/perf check slider tile --on phone       # only these, only there
scripts/perf where slider-chart                 # which part takes the time, and who waits for whom?
scripts/perf where slider-chart --step          # the same, and one frame from start to end
scripts/perf pass redevelop_negative            # why is this GPU pass slow? runs it alone
scripts/perf overview                           # is the GPU the bottleneck, and what frame rate does it fit?
scripts/perf snapshot before                    # keep the present code, also uncommitted...
scripts/perf compare --since before --in slider # ...and later see how much faster the code became
scripts/perf compare LANES=64,128 --in exact    # is a setting faster? add --passes to see where
scripts/perf compare shaders=HEAD --in slider   # my shaders against those of a commit
scripts/perf compare HEAD~1 --in tile           # my code against that of a commit, which needs a build
scripts/perf app                                # record the test build on the phone while you use it
scripts/perf history slider                     # earlier results
scripts/perf list                               # scenarios and settings
scripts/perf test                               # does the tool itself report what breaks?
```

The first `check` saves its times and pictures as the reference in `local/perf/`. Accept intended changes with `--accept`. A check fails if the middle step is over 5% slower (`--allow`), or on the phone if p90 is over twice that, in two processes. On the Mac the desktop draws with the same GPU, so its slow steps show but do not count.

Results are distributions: every step if there are up to 6, quantiles and a small histogram from 20. `--show each`, `quantiles`, `histogram` or `5,50,95` changes that. Bursts repeat until the middle is known to `--error` percent (2), or for about `--seconds`. A burst does not count if a fixed job on the GPU ran slower after it, because then the device was busy or hot. `compare` runs all variants in turns. Two copies of the same app still differ by up to 3% on the phone and 1.5% on the Mac, which its errors include, so use `perf pass` for smaller gains of one pass.

**To optimise something**, start with `overview`, take a `snapshot`, change one thing, and compare `--since` it. A snapshot is a commit without a branch, so nothing else in the repository changes. `snapshot NAME --of FOLDER` takes one of an experiment in another copy of the code. Git drops these commits after about two weeks.

**Live frames overlap:** the CPU prepares one while the GPU draws the one before. So the time of a step is the pace of frames, not how late they are. `overview` and `where` have that as the delay from the start of a step to its picture. Scenarios with live frames need `live: true`, and the bench refuses steps that leave work on the GPU without it.

Commits share a target folder. Cargo goes by the dates of files, so the script renews them before it builds a commit. If two commits still give the same program, `compare` says so.

**A new scenario** is an entry in `ALL` in `app/examples/perf/scenarios.rs`: how to prepare, and one step to repeat. The same step has to do the same work each time.

**A setting** is a `const` with a number in a shader, a `tune::number` in Rust, or an image format, such as `RGBA32FLOAT=rgba16float`. Changes of shaders and settings need no build. Only the Cargo feature `tune` has any of this, so the app itself is as compiled.

**A failure** says what broke, why, in which file and line, during which step, and where to look: in the app, a setting, the device or the tool. Its exit code is 1 if something is slower or different, and 2 if it could not measure.

`renderer/src/trace.rs` does the recording for `where`, `pass` and `app`. [Perfetto](https://ui.perfetto.dev) opens the `.json` beside a recording as a timeline. Wrap CPU work in `trace::span`, or `trace::span_of` if it moves bytes, and submit through `Gpu::submit`. A `Kernel` times its own passes. A span that only waits also belongs in `WAITS` in `scripts/recording.py`. `wgpu` cannot relate the clocks of the GPU and the CPU, so the script works out their offset: a pass starts after its submission and ends before a wait for it returns.

How to read a report:

- **While the GPU is idle** lists what each thread did meanwhile. Work there is worth doing earlier or on another thread.
- **Work without a span** is time that the recording can't explain. If there is much of it, wrap the suspects in `trace::span`.
- **`--step`** lists the parts of the step of middle length in order, and how much of each the GPU worked. A wait early in a step, followed by more work, means that the CPU and the GPU take turns.
- **With perfect overlap** is how long the busier side takes alone. It is a limit, not a forecast.
- **GB/s** of a pass counts every texture bound to it once. Near the bandwidth of the memory, smaller formats or fewer passes may help more than less arithmetic. It is a hint, as caches and compression are not in it.
- Passes can overlap on the GPU, above all on a Mac, so their shares may add up to more than 100%.

To reproduce the slider measurements on macOS, run `uv run --python 3.14 scripts/measure-renderer.py`. It renders a control chart through the same WGSL pipeline and saves the source chart, response diagrams, and CSV under `local/android-testing/`.

### Looks and papers

`app/src/looks.rs` lists the looks, and `renderer/src/paper.rs` the papers. Saved edits hold every setting, so changing a look does not change them. They hold its name only for its slider.

A look also has a kind of fold, or none, with its own thickness and wear. Looks on cotton, linen and wool have none. All but Clean also bring a border of 10 mm, the middle of its slider, and no big tears (`framing`). A border or a number of tears that was chosen by hand stays when the look changes. An edit with no border and the default number of tears is taken for one from when looks had no border, and gets one with its next look. `reroll` gives each look other folds and tears, always the same ones for a photo, so a preview shows what a tap will give.

The slider of a look changes the settings themselves, from `weakest` at 0% to the look at 100%, and as far again up to 150%. Settings that were changed by hand since the look was chosen stay. The renderer's settings hold places in the lists of papers and filters, and saved edits their ids. When a paper goes, `GONE` in the app's `edit.rs` says which one its edits open on, and which settings make up for the difference. An edit without a `paper` has none, so older edits don't change.

`renderer/src/darkroom.rs` has the physics of a print, as tables for `shaders/print.wgsl`, and `printer.rs` runs it. Exact and live renders both end in the density of the negative, and share the print from there:

1. The enlarger's light passes the negative. A matrix has what each layer of the paper sees, from the spectra of the lamp, the film's dyes and the paper, after the orange mask. Since film model 6, a 3D table (`enlarger.rs`) adds what no matrix can say: a layer sees more of the wrong dye the denser its own one is.
2. The light blurs in the enlarger's lens and the emulsion.
3. Each layer follows the paper's curve. Exposure is set like a test strip: middle grey lands on `grey`, and clear film gives `black`. Silver papers have a curve for each grade instead (`GRADES`), read off Ilford's data sheet for Multigrade FB Classic, and Contrast moves between them. The film then has a fixed contrast, and need not reach the black. Since film model 6, colour papers have a curve for each layer. With `paper_silver`, the shader adds neutral density in proportion to the mean of the three dyes, and the exposure makes up for it at middle grey.
4. The paper's grain follows Selwyn's law, so it depends on the size of a pixel on the print.
5. Viewing light scatters in the base between its two ways through the dyes.
6. A 3D table has the colour of every mix of dyes, from their spectra and the reflections inside the gelatin (Williams and Clapper, 1953).
7. The surface shades the picture and mirrors a lamp at 45°. Texture that falls between the pixels counts as roughness. Since film model 6, the texture comes from `mill.rs`.

Platinum replaces step 3 and the table of step 6. `renderer/src/iron.rs` solves the exposure of its coating in 16 slabs, by the Beer–Lambert law and first-order kinetics, and gives the image for every dose. The result depends only on the dose of a point, so it fits the same curve table, and the shader does not know about it. The channels of the curves then hold the substances of `Sheet::inks` instead of three layers: metal, and its brown form. `iron_dyes` has their colours. `IronPrint` picks the contrast of the copy negative and the exposure.

The constants marked as fitted were fitted to figure 11.3 of Mike Ware's [Platinomicon](https://www.mikeware.co.uk/downloads/Platinomicon.pdf) (2017), together with a cyanotype that the app no longer has. The tests hold points read off it. Table 7.1 gave the share of the image that forms in the light at each humidity, and its exposure ranges check the result.

Film model 5 took these from other sources:

- **Metal.** The red step and the share of brown particles were fitted to photographs of step tablets by the National Gallery of Art. The blacks agree with readings by Lewis and Koseki: L* 28, a* 1.8, b* 4.1.
- **Push.** The curves of Kodak Portra 800 (E-4040) and Tri-X 400 (F-4017), as slopes over middle grey. The constants are `COLOUR_PUSH` and `SILVER_PUSH` in `emulsion.rs`.
- **Bleach bypass.** Infrared densities that Deluxe published ([Film Atlas](https://www.filmatlas.com/entry/622)), over the dye density of Kodak's print film 2383.

`mill.rs` turns the way a sheet was made (`Make` in `paper.rs`) into numbers for `shaders/mill.wgsl`, which draws the sheet under a view: its slope, how that shades it, and how much of a coating it took up. `Printer` keeps the sheet until the view, the seed, the print size, **Press**, **Brushwork** or something in `Making` change, so other sliders don't pay for it. Fibres and bumps have their mean over a pixel in closed form. `Sheet::slope` and `shown` are the mean squares of all slopes and of those that show, and the rest becomes roughness. The `from_afar` tests compare this with averages of sheets drawn at 4 µm. For platinum, `Sheet::uneven` is the part of the uneven coating that shows, and `iron_dyes` gets only the rest, so that none counts twice.

Cloth has a shader of its own with the same output: `cloth.rs` with `shaders/cloth.wgsl`. `Recipe` in `mill.rs` has the numbers for one of the two. Its sheets belong to film model 6, since they only add sheets.

- **Weave.** A thread is a ridge that shows where it lies on top. Both the ridge and the edges of where it shows have their mean over a pixel in closed form, so a weave finer than the pixels fades away. The `from_afar` tests also look for moiré. `squares` works out the slopes of a weave from the same formulas.
- **Yarn.** Thickness, dye and slubs belong to a thread and change along it. The thickness varies half as much as the mass that spinners measure: 30% for flax and 13% for cotton ([Qualitative and statistical analysis of cotton-flax blend yarn](https://pmc.ncbi.nlm.nih.gov/articles/PMC9389251)).
- **Stretch.** `pulled` in `shaders/random.wgsl` moves the place on the sheet that a pixel shows, never the photo. Cloth also has a skew and a bow, and threads that stray by themselves (`strain` and `roam`). The amounts were chosen by eye, and are more than in the scans: the strongest waves of the pattern hold 0.23 of it in linen and 0.25 in cotton, against 0.39 and 0.52 there.
- **Threads from close by.** `Detail` in `cloth.rs` has the twisted fibres in each thread, the colour of threads and of single fibres, flecks of straw, and dark holes between threads with a soft shadow. Linen has all of it, cotton less, and wool only ink and colour. In wool, each fibre of the nap has a colour of its own. `cloth.wgsl` also writes a second plate, `lay`, with the direction of the top thread, the way to its middle and its colour. With it, `threads.wgsl` runs the ink along the threads before the print is developed. Paper uses `solid.wgsl`, in a module of its own, since even an unused branch changes how the GPU rounds old prints. All these amounts are estimates.
- **Limp cloth.** Since film model 9, `Cloth::before` keeps what a cloth was until then, and `Cloth::chosen` picks one for an edit. The new code is compiled only after `limp.wgsl`. Older cloth and all paper get `stiff.wgsl`, since even a branch that is never taken changed how the GPU rounds old prints. `wrinkled` in `cloth.wgsl` has the slope of the soft wrinkles in closed form. They belong to the sheet, not to `wear.wgsl`, so that they are kept while a border grows. Only a third of their slope reaches the sheen, or whole waves would shine in the dark parts. `clouds_at` has the uneven dye of felted wool. All amounts were chosen by eye.
- **Calibration.** Until film model 8, the spacings of linen and cotton, and the slopes and contrast of all cloth, come from the CC0 scans `rough_linen`, `stretch_poplin`, `crepe_satin` and `caban` of [Poly Haven](https://polyhaven.com/textures/fabric). None of them ships with the app. Prints of cotton have about as much contrast as the scans, those of wool a sixth less, and those of linen a quarter less, since its darkest holes looked like a pattern. Linen has been finer and denser than its scan since film model 9, by eye.
- **Making.** `Making` in `settings.rs` has the controls of the sheets, each relative to an ordinary one. `Cloth::made` and, for paper, `mill::sheet` turn them into a recipe. `making` in the app's `edit.rs` lists which sheet offers which, and `sheet_title` what the shared ones are called there. A control has to change its close-up clearly. Cloudiness, uneven rollers and the width of the brush did not, and are not offered.
- **No patterns that cloth does not have.** Check each material at pitches from 0.0175 to 0.235 mm, at both ends of its sliders. These gave false ones: a twill with as much weft as warp on top, whose steps look like zigzags; threads that all change at the same places, which makes square patches (each now starts elsewhere); shade around every thread that dives, which draws a maze (holes are now only where four threads meet); fibres with one length and one crimp; and random fields along the axes.
- **Close-ups.** In the list of papers, each preview has a square with its sheet from close by. `Film::close_up` prints an even tone at 0.0175 mm to a pixel, with the settings of the sheet but not those of the photo, and with twice the relief, which would hardly show at that size. The squares share layers of the thumbnails that the papers leave free, since a larger texture slows the first render down. While a finger moves a slider that changes the sheet, a larger close-up shows above it and is printed again for every frame. `close_up_pitch` in `app/src/ui/layout.rs` says how large a piece of the sheet each slider needs, and Ink bleed and Surface also get a dark part. All of them show the same place of the same sheet, chosen because slubs, pills and scars are near it. Sliders that do not change the sheet have a chart instead: `Subject` in `film.rs` draws grey steps, colours, enlarged grain, lines, a wall, a mosaic, lamps or a window, and `chart` in `layout.rs` picks one for each slider. The upper half has the slider at its usual value, and the lower half as it is now. Both go through the real film and print, but without the other tone settings (`Edit::alone`), which could wash the chart out. A fault of the lens is always shown at f/1.4 and without the others, so its chart is clearer than the photo. The tests called `sliders_of_the_…_have_charts` expect every slider to change its chart.
- **Sheen.** `Paper::shine` dims the sheen of loose fibres.

`mount.rs` has the border and the folds. A print with one of them takes another way:

- **The film does not change.** It has the size of the picture, and the picture stays on its pixels, so its grain is never resampled. The sheet around it is what lies askew. `Edit::framed` is the size with the border, and `Edit::inset` the width of the border in pixels. `View`, tiles of an export and the UI count pixels with the border, and `DetailKey` counts them without it.
- **The sheet is made for the whole region**, which `Edit::region` finds for each image. Its places can be negative, which is why the shaders of the sheets read `origin` as signed.
- **`wear.wgsl` changes the sheet** before the picture is printed on it. It bends the slope, takes off the coating, and cuts threads, which it knows from `lay`. So the lamp, the sheen and the ink need nothing new. It also writes how much of the sheet is there, for the table and the shadow.
- **Handling marks the sides.** `marks` in `mount.rs` rolls up to ten tears and rubbed places from the photo's seed, and `damaged` in `wear.wgsl` takes them out of the edge, so its shadow and bevel follow. Each kind of sheet is damaged in its own way there. `rips` and `ripped` do the same for big tears, from the photo's seed and `torn`, which counts the moves of their slider. Cloth and wool tear as if they were pulled apart since film model 8 (`Settings::stretches`): `beside_rip` has the line for each, and `thread_at` keeps a tear in cloth on its thread. Since film model 9, `cut_threads` ends the weave behind the cut, and `loose_yarn` draws the fringe, the long threads and those across a tear, each from its own number, so tiles agree. It is the slowest part of a frame while the border of cotton or linen moves. `warped` adds the slope of the sheet that curls beside them, so its shade and sheen follow.
- **`mounted.wgsl` replaces `flat.wgsl`** in `print.wgsl`. It exposes what is around the picture and adds the table. Prints without a mount never compile or run any of this.
- **A lamp stands beside every print** since film model 10 (`Mount::lit`), also beside one without a border. `lamp.wgsl` runs after `wear.wgsl` and turns the light, the shadow on the table, the cut edge, dust, hairlines and bent corners into two plates: what the light of the picture is multiplied with, and what is added to it. `lit.wgsl` applies them in the print, instead of `table.wgsl` and `surface.wgsl`. `Printer` keeps the plates until the sheet, its surface or the lamp changes, so sliders of the film don't pay for them. Everything is drawn in millimetres from the photo's seed and `folded`, so tiles agree and each look of a photo has its own dust. `Mount::dust` is the slider for it. Above the usual, `lamp.wgsl` draws more grids over the first, so what was there stays in its place.
- **Each material takes the lamp in its own way.** `Material` in `lamp.rs` has the numbers. Gloss mirrors the window and shows hairlines most, matte hardly mirrors, fibre paper waves and its coating cracks where a corner is bent, and platinum has no coating to scratch. Cloth has no hairlines, bent corners or cut edge, its fibres catch light, and dust sinks between its threads. All amounts were chosen by eye.

A new kind of wear belongs in `wear.wgsl` if it is about the sheet, in `held` of `mounted.wgsl` if it is about the light that made the print, and in `lamp.wgsl` if it is about the light on it, or lies on top.

`print.wgsl` is compiled with `sheet.wgsl`, or with `early-sheet.wgsl` for film models 3 to 5.

The spectra and curves of `enlarger.rs` were read off the vector drawings in Kodak's E-4050 (Portra 400, January 2025) and E-4021 (Portra Endura, October 2003). E-4050 has only the sum of the three dyes. Three bell curves with uneven sides add up to it with an RMS error of 0.008.

Steps 2 and 5 are skipped where they are too small to show, which leaves one pass. They count towards `Edit::padding`.

Film models 1 and 2 print with a tone curve per channel instead, applied in both `read_scan` and the live shader. The print controls still use it for a scan without paper. `print_medium` is an older print that simulates the grain of a second emulsion. It can't follow a slider, and the app doesn't offer it.

For a photo whose pixels already contain an edit, use `Edit::plain()` with **Grain** at zero, not `Edit::default()`. The default is the look **Clean**, which gets grain as soon as a film is chosen.

### Film model versions

`film_model` in an edit names the film and lens model it was made with. Version 1 is the model of 0.19 and earlier, which reads `profiles/negatives-0.19.json`. Edits and exports without the field are version 1. New edits use `FILM_MODEL` from `renderer/src/settings.rs`, which is version 10. Versions 2 to 10 read `profiles/emulsions.json` and have the same film, except that versions 5 to 10 have measured push development. Version 2 (up to 0.25) has papers that are only tone curves, and version 3 (0.26) prints platinum along the curve of a colour paper, and version 4 (0.27) has first guesses of its browns. Version 5 also has grades of silver paper and bleach bypass. `Settings::measured` is true from there on. Version 6 makes sheets as a paper mill does, and prints through the spectra of the film (`Settings::milled`). Version 7 has much stronger haze, softness, edge saturation and ghosts (`Settings::strong_lens`), and ghosts last until f/5.6 instead of f/2.8. A saved edit of version 6 with a closed lens looks the same in version 7, so it opens as that. Version 8 gathers wool with a **Curl** above 1 in ringlets (`Settings::ringlets`), and tears cloth and wool like sheets that were pulled apart (`Settings::stretches`). Version 9 wrinkles cloth, draws its loose threads one by one, and has denser linen and felted wool (`Settings::limp`). It changes nothing on paper, so a saved edit of version 7 or 8 that is not on cloth opens as version 9. Version 10 puts a lamp beside every print, with dust and slight marks (`Mount::lit`). Without paper it changes nothing, so such an edit of version 9 opens as version 10. Versions 1 to 9 must keep rendering the same bytes, so saved edits don't change. A change that alters the look of version 10 after a release needs a new version.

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
