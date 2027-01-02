# Developing Grainlegit

This page covers building, testing and releasing Grainlegit. For what the app does, see the [README](../README.md).

The [original plan](../PLAN.md) records the goals and performance targets from when the app was in Kotlin.

## Repository layout

One Cargo workspace with three crates:

| Path | Purpose |
| --- | --- |
| `app/` | The editor: interface, gallery, export and Android packaging. |
| `renderer/` | Develops photos on the GPU: film settings, `wgpu` pipelines and WGSL shaders. Knows nothing of the app. |
| `camera/` | Finds a Nikon camera on the Wi-Fi and gets photos from it, and has what to say to it over Bluetooth. Knows nothing of Android. `scripts/camera` tries it from a Mac. |
| `profiles/` | Emulsion parameters read by the renderer, with [calibration sources and method](../profiles/grain-calibration.md) |
| `scripts/` | Setup, build, install and release, and tools for the film model and measurements. |

### How a frame is made

1. `app/src/android/mod.rs` has the main thread. It passes touches to `Ui` (`app/src/ui/`), which changes its `State` and lays out a `Scene`, once for each refresh of the display (`frames.rs`). A scene is plain data.
2. `app/src/android/gpu.rs` has the GPU thread. It takes the latest scene and has `Engine` (`app/src/engine.rs`) develop the photo, if the edit or view changed, and paint the controls.
3. `Engine` asks `Film` (`renderer/src/film.rs`), the entry to the renderer. `Pipeline` takes an image through the stages: `source` (geometry), the adjustments, `lens`, `develop` (the density of the film), `plate` (the grain), and then either the scan or the print (`printer`, with the physics in `darkroom`).

Every render has the same steps: the density, the grain, and then a scan or a print (`Pipeline::read`). Only the grain is made in different ways. `encode` counts every dye cloud. While a slider moves, `encode_live` develops the last exact grain again, or that of a half-size draft. If only the print changes, the last exact negative is still the right one, so even a moving slider shows exact grain, faster than an approximation. A new scene interrupts an exact render, so touches never wait for one.

A stage keeps its last result in a `Memo` (`renderer/src/memo.rs`), under a key of its settings and the version of what it read. If one stage runs again, so does everything after it. The one exception is the grain in `encode_live`, which stands in for grain that is almost right.

The settings of the film are in groups by what reads them (`renderer/src/settings.rs`): `Negative` for the density, `Clouds` for the grain, `Scan` for how both are read, and `Printing` for the print. A stage gets only its groups, and they are its key. So the compiler makes sure that a stage runs again when it has to, and that no other slider makes it run. Exports still store one flat list.

Compiled shaders stay in `compiled-shaders` in the app's files. Without that file, a launch takes about 0.3 s longer. The shaders for borders, folds and cloth are only compiled on another thread after the launch (`Printer::compile_ahead`), which then saves them too. Compiled on first use, they held up the first look by 1.5 s.

The menu is composed in `app/src/controls.rs`, and nowhere else. A `Panel` is a tab, and a `Section` is a row of controls in it under a heading. `Section::controls` lists them for an edit, and the layout only draws that list. What the film or the paper does not have is not in the list. What waits for another control, such as the wear of a fold that is not there, is in the list but not `ready`, so that it keeps its place. `Section::reset` takes a section back to the look (`Edit::untouched`), and its heading has a dot when that would change something. A setting without a slider needs a line there. Every slider needs a place in one section, which a test checks.

`app/src/import.rs` has the thread that talks to a camera. It takes `Order`s, answers with `Heard`, and connects again by itself. What is on the screen goes first, then downloads, and then the details of further photos. A camera's network profile pairs with one device, so a phone and a Mac each need their own.

It looks for a camera on all present networks first, also on the phone's hotspot. Opening the gallery already connects there (`Order::Ahead`), but asks for nothing and never leaves the Wi-Fi. Without a camera there, `Phone::prepare` greets it over Bluetooth in the background, up to the last word before it starts its Wi-Fi. A tap then only has to send that. If somebody waits for the camera and it is not there, `Phone::reach` has it start its own Wi-Fi and joins that, while it keeps looking on the present one:

- `app/src/android/bluetooth.rs` greets the camera, pairs the phone with it if needed, reads the name and password of its Wi-Fi, and asks it to start. The camera starts only after Bluetooth is disconnected, and then is silent over Bluetooth. Pairing has two halves. The camera accepts the app over Bluetooth LE, but starts its Wi-Fi only once classic Bluetooth is paired too. That pairing belongs to the phone. If another app made it, this one tries to use it, and advises to forget it only if no Wi-Fi comes.
- `app/src/android/wifi.rs` asks Android for that network. Android asks the user the first time. The channels to look at first save a scan of several seconds. If the camera's Wi-Fi is not up by then, Android scans everything, which takes 5 seconds and cannot be cut short, so `START` is rather too long than too short.
- On its own Wi-Fi the camera takes every phone by the same id (`PHONE`). On other networks it knows the app by an id of its own. Both ids come from Android's id for the phone and the signing key, so they survive a new installation.

From the tap, this takes about 5 seconds if the camera was greeted ahead, and 7 otherwise. Close to 2 are the camera starting its Wi-Fi, and another 2 are a fixed delay before it gives out an address.

`app/src/android/app.rs` opens and saves photos, and gives slow work to other threads. They answer with `News`. Only `app/src/android/` needs a phone. Everything else also runs in the tests on macOS.

## Build and run on Android

The app is Rust, without Kotlin, Gradle or a UI framework. Android reports Bluetooth only to a subclass, which native code cannot make, so `app/java/` has one Java class that passes these reports on to Rust. Its `Ui` turns touches into a `Scene`, which is plain data, and its `Engine` develops the photo and draws the scene with the same `wgpu` device. Android features such as the photo library come through JNI.

Install a JDK (17 or 21) for that class and the SDK's tools, `rustup`, and Android SDK Command-line Tools (latest). Set `ANDROID_HOME` if your SDK is outside `~/Library/Android/sdk` on macOS or `~/Android/Sdk` on Linux.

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

The app saves recent edits and their seeds locally and leaves the original intact unless you replace it. Tap the save icon, then **Save a copy** to save a JPEG, or a PNG for a print with a border or a fold, to `Pictures/Grainlegit` or **Replace original** to overwrite the photo. The Vulkan renderer applies geometry to both the preview and padded export tiles. The exporter stages the final RGB rows in the app cache before encoding. Allow approximately three bytes of temporary disk space per output pixel, plus space for the JPEG. Cancelled exports remove their temporary files and any unpublished MediaStore entry.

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
scripts/perf compare --since before --in slider,fold* # ...and later see how much faster the code became
scripts/perf compare LANES=64,128 --in exact    # is a setting faster? add --passes to see where
scripts/perf compare shaders=HEAD --in slider   # my shaders against those of a commit or folder
scripts/perf compare HEAD~1 --in tile           # my code against that of a commit, which needs a build
scripts/perf pictures --since before            # which of a hundred kinds of print look different now?
scripts/perf app                                # record the test build on the phone while you use it
scripts/perf history slider                     # earlier results
scripts/perf list                               # scenarios and settings
scripts/perf test                               # does the tool itself report what breaks?
```

The first `check` saves its times and pictures as the reference in `local/perf/`. Accept intended changes with `--accept`. A check fails if the middle step is over 5% slower (`--allow`), or on the phone if p90 is over twice that, in two processes. On the Mac the desktop draws with the same GPU, so its slow steps show but do not count.

Results are distributions: every step if there are up to 6, quantiles and a small histogram from 20. `--show each`, `quantiles`, `histogram` or `5,50,95` changes that. Bursts repeat until the middle is known to `--error` percent (2), or for about `--seconds`. A burst does not count if a fixed job on the GPU ran slower after it, because then the device was busy or hot. `compare` runs all variants in turns. Two copies of the same app still differ by up to 3% on the phone and 1.5% on the Mac, which its errors include, so use `perf pass` for smaller gains of one pass.

**To optimise something**, start with `overview`, take a `snapshot`, change one thing, and compare `--since` it. A snapshot is a commit without a branch, so nothing else in the repository changes. `snapshot NAME --of FOLDER` takes one of an experiment in another copy of the code. Git drops these commits after about two weeks. To measure a scenario that the old code does not have yet, just name it: `compare` then builds the old code with the present bench. With several scenarios, a short table at the end sums them up.

**To change how prints look, or to be sure that nothing did**, use `pictures`. It prints the scene of `scripts/prints.py` on every sheet and with every kind of wear, with the old and the new code, and lists which differ. `local/perf/prints/NAME.png` has both beside each other, with the largest change enlarged. Name some prints to get only those. Here and in `check`, a difference of 1 of 255 counts as rounding.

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

An edit has a look, the strength of it, and what was changed by hand. `Edit::get` gives the latter, or else `Edit::base`: the value of the look at its strength. `Look` lists what differs from the usual, with a border and wear of its own, and what it doesn't have is zero at every strength. The last column of `tools!` says how a setting follows the strength: `Grows` from nothing, `From` another value, or `Stays`. What says which kind of film, sheet or fold it is stays, and so does everything that weaves a sheet again, which would be too slow; its relief and its colour fade instead. The sheet only moves at the stops of the slider, since `wear.wgsl` and `lamp.wgsl` take most of a frame. `State::select_look` gives the print another turn (`Mounted::roll`) with each tap. Edits from before that had all values of their look. `Edit::on_older_look` keeps what they had, and `came_with_older_look` lets go of it with the next look. The renderer's settings hold places in the lists of papers and filters, and saved edits their ids. When a paper goes, `GONE` in the app's `edit.rs` says which one its edits open on, and which settings make up for the difference. An edit without a `paper` has none.

`renderer/src/darkroom.rs` has the physics of a print, as tables for `shaders/print.wgsl`, and `printer.rs` runs it. Exact and live renders both end in the density of the negative, and share the print from there:

1. The enlarger's light passes the negative. A matrix has what each layer of the paper sees, from the spectra of the lamp, the film's dyes and the paper, after the orange mask. A 3D table (`enlarger.rs`) adds what no matrix can say: a layer sees more of the wrong dye the denser its own one is.
2. The light blurs in the enlarger's lens and the emulsion.
3. Each layer follows the paper's curve. Exposure is set like a test strip: middle grey lands on `grey`, and clear film gives `black`. Silver papers have a curve for each grade instead (`GRADES`), read off Ilford's data sheet for Multigrade FB Classic, and Contrast moves between them. The film then has a fixed contrast, and need not reach the black. Colour papers have a curve for each layer. With `paper_silver`, the shader adds neutral density in proportion to the mean of the three dyes, and the exposure makes up for it at middle grey.
4. The paper's grain follows Selwyn's law, so it depends on the size of a pixel on the print.
5. Viewing light scatters in the base between its two ways through the dyes.
6. A 3D table has the colour of every mix of dyes, from their spectra and the reflections inside the gelatin (Williams and Clapper, 1953).
7. The surface shades the picture and mirrors a lamp at 45°. Texture that falls between the pixels counts as roughness. The texture comes from `mill.rs`.

Platinum replaces step 3 and the table of step 6. `renderer/src/iron.rs` solves the exposure of its coating in 16 slabs, by the Beer–Lambert law and first-order kinetics, and gives the image for every dose. The result depends only on the dose of a point, so it fits the same curve table, and the shader does not know about it. The channels of the curves then hold the substances of `Sheet::inks` instead of three layers: metal, and its brown form. `iron_dyes` has their colours. `IronPrint` picks the contrast of the copy negative and the exposure.

The constants marked as fitted were fitted to figure 11.3 of Mike Ware's [Platinomicon](https://www.mikeware.co.uk/downloads/Platinomicon.pdf) (2017), together with a cyanotype that the app no longer has. The tests hold points read off it. Table 7.1 gave the share of the image that forms in the light at each humidity, and its exposure ranges check the result.

These come from other sources:

- **Metal.** The red step and the share of brown particles were fitted to photographs of step tablets by the National Gallery of Art. The blacks agree with readings by Lewis and Koseki: L* 28, a* 1.8, b* 4.1.
- **Push.** The curves of Kodak Portra 800 (E-4040) and Tri-X 400 (F-4017), as slopes over middle grey. The constants are `COLOUR_PUSH` and `SILVER_PUSH` in `emulsion.rs`.
- **Bleach bypass.** Infrared densities that Deluxe published ([Film Atlas](https://www.filmatlas.com/entry/622)), over the dye density of Kodak's print film 2383.

`mill.rs` turns the way a sheet was made (`Make` in `paper.rs`) into numbers for `shaders/mill.wgsl`, which draws the sheet under a view: its slope, how that shades it, and how much of a coating it took up. `Printer` keeps the sheet until the view, the seed, the print size, **Press**, **Brushwork** or something in `Making` change, so other sliders don't pay for it. Fibres and bumps have their mean over a pixel in closed form. `Sheet::slope` and `shown` are the mean squares of all slopes and of those that show, and the rest becomes roughness. The `from_afar` tests compare this with averages of sheets drawn at 4 µm. For platinum, `Sheet::uneven` is the part of the uneven coating that shows, and `iron_dyes` gets only the rest, so that none counts twice.

Cloth has a shader of its own with the same output: `cloth.rs` with `shaders/cloth.wgsl`. `Recipe` in `mill.rs` has the numbers for one of the two.

- **Weave.** A thread is a ridge that shows where it lies on top. Both the ridge and the edges of where it shows have their mean over a pixel in closed form, so a weave finer than the pixels fades away. The `from_afar` tests also look for moiré. `squares` works out the slopes of a weave from the same formulas.
- **Yarn.** Thickness, dye and slubs belong to a thread and change along it. The thickness varies half as much as the mass that spinners measure: 30% for flax and 13% for cotton ([Qualitative and statistical analysis of cotton-flax blend yarn](https://pmc.ncbi.nlm.nih.gov/articles/PMC9389251)).
- **Stretch.** `pulled` in `shaders/random.wgsl` moves the place in the weave that a pixel shows, never the photo. Cloth also has a skew and a bow, and threads that stray by themselves (`strain` and `roam`). The amounts were chosen by eye, and are more than in the scans: the strongest waves of the pattern hold 0.23 of it in linen and 0.25 in cotton, against 0.39 and 0.52 there.
- **Threads from close by.** `Detail` in `cloth.rs` has the twisted fibres in each thread, the colour of threads and of single fibres, flecks of straw, and dark holes between threads with a soft shadow. Linen has all of it, cotton less, and wool only ink and colour. In wool, each fibre of the nap has a colour of its own. `cloth.wgsl` also writes a second plate, `lay`, with the direction of the top thread, the way to its middle and its colour. With it, `threads.wgsl` runs the ink along the threads before the print is developed. Paper uses `solid.wgsl`, in a module of its own, since even an unused branch changes how the GPU rounds. All these amounts are estimates.
- **Limp cloth.** The wear of cloth is compiled after `limp.wgsl`, and that of paper after `stiff.wgsl`, so that neither pays for the other. `Cloth::counted` is the slope that the roughness of a cloth already counts. `wrinkled` in `wrinkles.wgsl` has the height and slope of the soft wrinkles in closed form. `shift.wgsl` works them out, for the light in `cloth.wgsl` and to bend the picture (see [Adding a shift](#adding-a-shift)). They are kept while a border grows. Only a third of their slope reaches the sheen, or whole waves would shine in the dark parts. `clouds_at` has the uneven dye of felted wool. All amounts were chosen by eye.
- **Calibration.** The spacings of cotton, and the first slopes and contrast of all cloth, come from the CC0 scans `rough_linen`, `stretch_poplin`, `crepe_satin` and `caban` of [Poly Haven](https://polyhaven.com/textures/fabric). None of them ships with the app. Prints of cotton have about as much contrast as the scans, those of wool a sixth less, and those of linen a quarter less, since its darkest holes looked like a pattern. Linen is finer and denser than its scan, and wool is felted instead of brushed, by eye.
- **Making.** `Making` in `settings.rs` has the controls of the sheets, each relative to an ordinary one. `Cloth::made` and, for paper, `mill::sheet` turn them into a recipe. `making` in the app's `edit.rs` lists which sheet offers which, and `sheet_title` what the shared ones are called there. A control has to change its close-up clearly. Cloudiness, uneven rollers and the width of the brush did not, and are not offered.
- **No patterns that cloth does not have.** Check each material at pitches from 0.0175 to 0.235 mm, at both ends of its sliders. These gave false ones: a twill with as much weft as warp on top, whose steps look like zigzags; threads that all change at the same places, which makes square patches (each now starts elsewhere); shade around every thread that dives, which draws a maze (holes are now only where four threads meet); fibres with one length and one crimp; and random fields along the axes.
- **Close-ups.** In the list of papers, each preview has a square with its sheet from close by. `Film::close_up` prints an even tone at 0.0175 mm to a pixel, with the settings of the sheet but not those of the photo, and with twice the relief, which would hardly show at that size. The squares share layers of the thumbnails that the papers leave free, since a larger texture slows the first render down. While a finger moves a slider that changes the sheet, a larger close-up shows above it and is printed again for every frame. The slider's row in the table of `Tool` (`app/src/edit.rs`) says how large a piece of the sheet it needs (`Shows::CloseUp`), and Ink bleed and Surface also get a dark part. All of them show the same place of the same sheet, chosen because slubs, pills and scars are near it. Sliders that do not change the sheet have a chart instead: `Subject` in `film.rs` draws grey steps, colours, enlarged grain, lines, a wall, a mosaic, lamps or a window, and the slider's row picks one (`Shows::Chart`). The upper half has the slider at its usual value, and the lower half as it is now. Both go through the real film and print, but without the other tone settings (`Edit::alone`), which could wash the chart out. A fault of the lens is always shown at f/1.4 and without the others, so its chart is clearer than the photo. The tests called `sliders_of_the_…_have_charts` expect every slider to change its chart.
- **Sheen.** `Paper::shine` dims the sheen of loose fibres.

`mount.rs` has the border and the folds. A print with one of them takes another way:

- **The film does not change.** It has the size of the picture, and the picture stays on its pixels unless wrinkles or folds move it, so the grain of a flat print is never resampled. The sheet around it is what lies askew. `Edit::framed` is the size with the border, and `Edit::inset` the width of the border in pixels. `View`, tiles of an export and the UI count pixels with the border, and `DetailKey` counts them without it.
- **The sheet is made for the whole region**, which `Edit::region` finds for each image. Its places can be negative, which is why the shaders of the sheets read `origin` as signed.
- **`wear.wgsl` changes the sheet** before the picture is printed on it. It bends the slope, takes off the coating, and cuts threads, which it knows from `lay`. So the lamp, the sheen and the ink need nothing new. It also writes how much of the sheet is there, for the shadow.
- **Handling marks the sides.** `marks` in `mount.rs` rolls up to fifteen tears and rubbed places from the photo's seed and `handled`, as many as `handling` says, and `damaged` in `wear.wgsl` takes them out of the edge, so its shadow and bevel follow. Each kind of sheet is damaged in its own way there. `rips` and `ripped` do the same for big tears, from the photo's seed and `torn`, which counts the moves of their slider. Cloth and wool tear as if they were pulled apart: `beside_rip` has the line for each, and `thread_at` keeps a tear in cloth on its thread. `cut_threads` ends the weave behind the cut, and `loose_yarn` draws the fringe, the long threads and those across a tear, each from its own number, so tiles agree. It is the slowest part of a frame while the border of cotton or linen moves. `warped` adds the slope of the sheet that curls beside them, so its shade and sheen follow.
- **`mounted.wgsl` replaces `flat.wgsl`** in `print.wgsl`. It exposes what is around the picture. Prints without a mount never compile or run any of this.
- **A lamp stands beside every print**, also beside one without a border (`Mount::lit`). The shadow, the light on the sheet, and dust are layers (`layers.rs`). They run after `wear.wgsl`, in one pass in `lamp.wgsl`, and make three plates: what the light of the picture is multiplied with, what is added to it, and the shadow. `lit.wgsl` applies them in the print. `Printer` keeps the plates until the sheet, its surface, the lamp or a number of a layer changes, so sliders of the film don't pay for them. Everything is drawn in millimetres from the photo's seed and `dusted`, so tiles agree. `Mount::light` fades the lamp in, so that a weak look begins at the photo. `Mount::dust` is the slider for it. Above the usual, `dust.wgsl` draws more grids over the first, so what was there stays in its place.
- **The image is clear beside the sheet.** `shadow.wgsl` makes only a shadow, as black with some alpha. A `Stack` has the light of what covers a pixel, how much of it is covered (`cover`), and the shadow below (`shade`), which is a third plate. `lit.wgsl` makes colours of them that are multiplied with alpha, `present.wgsl` lays them on the grey of the editor, and `Pipeline::read_rgba` divides them again for a file. `Edit::is_clear` says whether an edit can have clear parts, and `Format::of` in `export.rs` then picks PNG.
- **Each material takes the lamp in its own way.** `Material` in `lamp.rs` has the numbers. Gloss mirrors the window and shows hairlines most, matte hardly mirrors, fibre paper waves and its coating cracks where a corner is bent, and platinum has no coating to scratch. Cloth has no hairlines, bent corners or cut edge, its fibres catch light, and dust sinks between its threads. All amounts were chosen by eye.

`age.rs` has what years do to a print (`Mount::aging`, `aging_turn`, `age` and `yellowing`):

- **A history has times, not looks.** `History::new` works out on the CPU when each place touches the glass, how far in it is for air and damp, when each part of a crack got there, and when each piece comes off. It depends only on the photo's seed, the shape of the picture and `aging_turn`, and `Printer` keeps the last one. The sliders change `Params`, which `age.wgsl` compares with the maps. So nothing fades in, and dragging does not work anything out again.
- **The maps are coarse, and the edges are not.** A map divided by its slope is a distance in millimetres, to which the shader adds its own roughness. Cracks are lines in a buffer, with a list for each cell. The outline of a missing piece is its cracks: `comes_off` looks for a node of the map that no crack parts from the pixel.
- **The border stretches a history** instead of making a new one, so damage stays in its place while a border grows. Everything also grows with the print.
- **It runs after `wear.wgsl`** and writes three plates: the sheet with its new shape, what is left of the dyes with the yellowing, and what is left of the surface. `aged.wgsl` stands in for `solid.wgsl` in the print, and `uneven.wgsl` for `even.wgsl` in the lamp. Prints that are as new don't run or bind any of it.
- **Paper and cloth share `years.wgsl`**, which has the bindings and the maps. After it comes `age.wgsl` for paper, or `weather.wgsl` for cloth, which also writes the `state` of `wear.wgsl` again, because threads break. In the print, `faded.wgsl` stands in for `fast.wgsl` after `threads.wgsl`. `Printing::agings` says which ways a sheet has.

A new kind of wear belongs in `shifts.rs` if lines bend with it, in `wear.wgsl` if it is about the sheet, in `age.wgsl` if it takes time or changes the dyes, in `held` of `mounted.wgsl` if it is about the light that made the print, and in a layer if it is about the light on it, or lies under or over it.

### Adding a layer

A layer is anything around the print that scales its light or adds to it, such as tape, a frame, or glass with scratches and reflections. It takes three things:

1. `shaders/NAME.wgsl` with `fn add_NAME(at: Spot, below: Stack) -> Stack`, which gets what lies below and returns it with the layer on top. `Spot` has the place in millimetres, the slope of the sheet and the light there. `cell`, `thin` and `rough` help with random things.
2. A function in Rust that gives its numbers for a print, or None if the print doesn't have it. `Scene::dice` has random numbers that stay the same for a photo. What the user can change goes into `Mount`, and gets a row in the table of `Tool` and a place in a section of the Table tab (`controls.rs`).
3. A line at its place in `LAYERS`, which also says how much room it needs beside the sheet.

The rest is shared: caching, borders, tiles of an export, and tuning with `scripts/perf`, which reads every `const` of a shader. The shader of a print has only the layers that it has, so a layer costs nothing where it is not used. `test-swatch.wgsl` is the smallest example, and only the tests have it. A new set of layers compiles when a print first needs it. If that takes too long on a phone, add it to `Printer::compile_ahead`.

A layer can't move or blur the picture. What bends the print itself is a shift. Thick or frosted glass over everything needs a pass of its own after the print.

### Adding a shift

A shift moves the print out of its place, so that lines bend. Wrinkles and folds do, seen a little from the side: what stands higher looks further from the eye. `shifts.rs` lists them all, and explains at its top how to add one:

1. `shaders/NAME.wgsl` with `fn move_NAME(at: Place, own: Name) -> Moved`. It gives the height of the sheet there and its slope, or how far the sheet slid to the side, or both.
2. A line in `SHIFTS` with its numbers for a print, and the most that it moves anything. Tiles of an export are made that much larger.

`shift.wgsl` adds them up in one plate: for each pixel, the way to the place of the flat print that shows there. The weave, the edge, the wear, the years and the picture all look places up with `shifted`, so they stay together. A new effect that reads places through `shifted` moves along, and one that doesn't stays put. The fine texture of paper stays put, since nobody could tell.

- **It is fast** because of `soft`. What changes slowly is worked out every 0.4 mm and read between. Folds are too narrow for that. The plate is kept until the sheet changes, so sliders of the film only pay for reading the picture between its pixels. A print that nothing moves has no plate.
- **The grain stays.** `between_pixels` in `mounted.wgsl` is sharper than the usual filter, or the grain would look softer in some places. It keeps at least 80% of the contrast of the finest grain, and `RIM` limits the bright lines that this would draw beside edges.
- **A weak look begins at the photo**, so its strength also scales how far the picture moves.
- **Without a border,** the sides stay where they are, since there is nothing to show beside them.
- `test-push.wgsl` is the smallest example, and only the tests have it.

The spectra and curves of `enlarger.rs` were read off the vector drawings in Kodak's E-4050 (Portra 400, January 2025) and E-4021 (Portra Endura, October 2003). E-4050 has only the sum of the three dyes. Three bell curves with uneven sides add up to it with an RMS error of 0.008.

Steps 2 and 5 are skipped where they are too small to show, which leaves one pass. They count towards `Edit::padding`.

A scan without paper has a tone curve per channel for the print controls instead, applied in both `read_scan` and the live shader.

For a photo whose pixels already contain an edit, use `Edit::plain()` with **Grain** at zero, not `Edit::default()`. The default is the look **Clean**, which gets grain as soon as a film is chosen.

### One film model

There is one model of film, lens and paper. A saved edit holds settings, not a version, so it always opens with the current look. `Edit::restore` in the app's `edit.rs` reads older edits: it ignores what is gone, such as `filmModel`, and moves a setting when its meaning changed.

`scripts/fit-film-model.py` writes the negatives in `profiles/emulsions.json` from the datasheets. It starts from `profiles/negatives-0.19.json`, which the app itself doesn't read. See the [calibration notes](../profiles/grain-calibration.md).

To render photos with chosen edits on macOS, set `GRAINLEGIT_JOBS` to a JSON file and run `cargo test --locked --package grainlegit-renderer write_render_jobs`. The comment on that test in `renderer/src/pipeline_test.rs` describes the format.

## Test on macOS

```sh
scripts/test             # format, build and all tests, in about a minute
scripts/test from_afar   # only tests with this in their name
cargo test --locked      # the same tests, one suite after the other
```

`scripts/test` also builds the bench of `scripts/perf`, which `cargo test` leaves out.

The app tests drive the whole editor without a phone. Set `GRAINLEGIT_SCREENS` to a folder to get their screenshots.

The renderer tests run the WGSL pipelines on Metal through `wgpu` with synthetic inputs, and compare them against values from the original Metal reference renderer. They also cover geometry and grain continuity across tiles. Keep private test photos and local renders under `local/` or outside this repository.

## Dependency notices

Run `uv run --python 3.14 scripts/dependency-notices.py` to inventory the resolved Rust dependency licenses and collect Rust notice texts under `local/`. The encoder's sRGB ICC profile was generated with Little CMS.
