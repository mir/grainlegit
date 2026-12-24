# Developing Grainlegit

This page covers building, testing and releasing Grainlegit. For what the app does, see the [README](../README.md).

The [original plan](../PLAN.md) records the goals and performance targets from when the app was in Kotlin.

## Repository layout

One Cargo workspace with two crates:

| Path | Purpose |
| --- | --- |
| `app/` | The editor: interface, gallery, erase, export and Android packaging. |
| `renderer/` | Develops photos on the GPU: film settings, `wgpu` pipelines and WGSL shaders. Knows nothing of the app. |
| `profiles/` | Emulsion parameters read by the renderer, with [calibration sources and method](../profiles/grain-calibration.md) |
| `scripts/` | Setup, build, install and release, and tools for models and measurements. |

### How a frame is made

1. `app/src/android/mod.rs` has the main thread. It passes touches to `Ui` (`app/src/ui/`), which changes its `State` and lays out a `Scene`, once for each refresh of the display (`frames.rs`). A scene is plain data.
2. `app/src/android/gpu.rs` has the GPU thread. It takes the latest scene and has `Engine` (`app/src/engine.rs`) develop the photo, if the edit or view changed, and paint the controls.
3. `Engine` asks `Film` (`renderer/src/film.rs`), the entry to the renderer. `Pipeline` takes an image through the stages: `source` (removals and geometry), the adjustments, `lens`, `develop` (the density of the film), `plate` (the grain), and the scan.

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

A build downloads ONNX Runtime and Qualcomm's NPU libraries from Maven Central by checksum, and MI-GAN through `scripts/ai-models`. Set `GRAINLEGIT_APP_ID` and `GRAINLEGIT_APP_NAME` for another test build. A test build also finds SAM 3.1 in `sam31/` and OSOR in `osor-sm8850-phase2-1/` under its external files folder, and opens `photo.jpg` from there.

Versions before 0.22 were written in Kotlin. The app takes over their recent edits, removals and downloaded OSOR, so it keeps their app id, launcher name and edit format.

NativeActivity gives screen readers nothing to read, so TalkBack does not work.

The first device target is the Xiaomi 17 Ultra. Enable USB debugging, connect the phone, and accept its debugging prompt. Open a photo and pinch out for a source-pixel crop or pinch in to see the full frame. Hold the compare icon in the top bar to see the original.

The app saves recent edits and their seeds locally and leaves the original intact unless you replace it. Tap the save icon, then **Save a copy** to save a JPEG to `Pictures/Grainlegit` or **Replace original** to overwrite the photo. The Vulkan renderer applies retouch layers and geometry to both the preview and padded export tiles. The exporter stages the final RGB rows in the app cache before encoding. Allow approximately three bytes of temporary disk space per output pixel, plus space for the JPEG. Cancelled exports remove their temporary files and any unpublished MediaStore entry.

### SAM 3.1 on SM8850

Use the [SAM 3.1 ONNX export](https://huggingface.co/smile-forge/sam3.1-onnx/tree/47874a1f1d996211f6cc11bc6201a36af87a3fd6). Place `image-encoder.onnx`, `image-encoder.onnx.data`, and `click-decoder.onnx` together in a local model directory. With the QAIRT 2.52 x86-64 Linux libraries on `LD_LIBRARY_PATH`, run `uv run scripts/compile-sam31.py MODEL_DIR` to generate the context under `MODEL_DIR/sm8850`.

Set `GRAINLEGIT_SAM31_MODEL_DIR` to the model directory to bundle SAM 3.1. A release requires it. Erase offers tap selection on SM8850 phones with SAM 3.1. Brush selection and the bundled MI-GAN CPU fill work without it.

`scripts/android release` signs with `release.p12` and `release.pass` from `${XDG_CONFIG_HOME:-$HOME/.config}/grainlegit`. Override the paths with `GRAINLEGIT_RELEASE_KEYSTORE` and `GRAINLEGIT_RELEASE_PASSWORD_FILE`. Raise `versionCode` and `versionName` in `app/AndroidManifest.xml` first.

On SM8850, open **Erase → Download OSOR** to install the Phase II removal model. It uses about 4.3 GiB of storage and runs on the phone's NPU. Once installed, Erase uses it for the precise fill.

For the model release assets, run `scripts/package-osor-sm8850 COMPILED_MODEL_DIR OUTPUT_DIR`. It checks the pinned context hashes before creating three packs with the [model license](../app/assets/licenses/OSOR-SDXL-Model.txt) and [provenance notice](../app/assets/licenses/OSOR-SDXL-NOTICE.txt).

Use `scripts/android logs` for the adapter, frame intervals and how long models take. The film times end at GPU completion. For the GPU time of each stage, run `adb shell setprop debug.grainlegit.stages 1` and start the app again. Collect an Android FrameTimeline/Perfetto trace for input-to-display measurements. Run the WGSL direct-scan, optical-print, and tile parity checks on macOS with `cargo test --locked --package grainlegit-renderer`.

To reproduce the slider measurements on macOS, run `uv run --python 3.14 scripts/measure-renderer.py`. It renders a control chart through the same WGSL pipeline and saves the source chart, response diagrams, and CSV under `local/android-testing/`.

### Film model versions

`film_model` in an edit names the film and lens model it was made with. Version 1 is the model of 0.19 and earlier, which reads `profiles/negatives-0.19.json`. Edits and exports without the field are version 1. New edits use `FILM_MODEL` from `renderer/src/settings.rs`, which is version 2 and reads `profiles/emulsions.json`. Version 1 must keep rendering the same bytes, so saved edits don't change and Erase can still match the grain in old exports. A change that alters the look of version 2 after a release needs a new version.

`scripts/fit-film-model.py` writes the negatives of version 2 from the datasheets. See the [calibration notes](../profiles/grain-calibration.md).

To render photos with chosen edits on macOS, set `GRAINLEGIT_JOBS` to a JSON file and run `cargo test --locked --package grainlegit-renderer write_render_jobs`. The comment on that test in `renderer/src/pipeline_test.rs` describes the format.

## Test on macOS

```sh
cargo test --locked
```

The app tests drive the whole editor without a phone. Set `GRAINLEGIT_SCREENS` to a folder to get their screenshots.

The renderer tests run the WGSL pipelines on Metal through `wgpu` with synthetic inputs, and compare them against values from the original Metal reference renderer. They also cover retouch compositing, geometry, grain continuity across tiles, and reopening exports with baked grain. Keep private test photos and local renders under `local/` or outside this repository.

## Future ideas

Ideas for matching grain and texture in Erase fills that we have not built yet. An offline test fitted the app's dye-cloud grain model to scans with CMA-ES. On colour scans it did not beat the current measured top-up, so the app only redraws its own model on reopened exports.

| Idea | What it would add | Starting points |
| --- | --- | --- |
| Spectrum-shaped noise with a per-tone lookup table | One white-noise field filtered to the measured colour power spectrum, then mapped through quantiles of the real grain residual in each brightness bin. Gives clumps, tone-dependent strength and channel correlation, fitted in closed form. | [Heitz & Neyret 2018](https://dl.acm.org/doi/10.1145/3233304), [random-phase noise](http://www.ipol.im/pub/art/2011/ggm_rpn/index.html), [PGNM report](https://arxiv.org/abs/2610.39868) |
| AV1-style grain estimation | Autoregressive grain filter and a piecewise-linear strength curve over brightness, estimated from denoised flat blocks. Cheap fallback. | [SVT-AV1 film grain](https://github.com/AOMediaCodec/SVT-AV1/blob/main/Docs/Appendix-Film-Grain-Synthesis.md), [Norkin & Birkbeck 2018](https://norkin.org/pdf/DCC_2018_AV1_film_grain.pdf) |
| Closed-form Boolean grain estimation | Cloud size and blur estimated from a scan's residual autocorrelation and variance per tone, as a starting point for the search. | [Zhang et al. 2023](https://dl.acm.org/doi/10.1145/3592127) |
| Neural grain | A small network that predicts grain parameters from a patch (to seed the search), or synthesises grain directly. Needs training data from real scans and licence checks. | [FGA-NN](https://arxiv.org/abs/2506.14350), [Style-FG](https://dl.acm.org/doi/10.1145/3587819.3590992), [Neural Film Grain Rendering](https://github.com/Gwilherm-LESNE/Neural_Film_Grain_Rendering) |
| Oriented and periodic texture | Fabric, weaves and other directional or repeating structure that is finer than the model fill: oriented spectra (Gabor noise by example, steerable pyramid statistics) and periodic plus random decomposition, with patch copying kept for larger elements. | [Gabor noise by example](https://graphics.cs.kuleuven.be/publications/GLLD12GNBE), [Portilla–Simoncelli](https://docs.plenoptic.org/), [Moisan 2011](https://doi.org/10.1007/s10851-010-0227-1) |
| Distribution losses for the fit | Sliced-Wasserstein distance on band responses as the search objective, so the fit matches whole distributions rather than standard deviations. | [Heitz et al. 2021](https://openaccess.thecvf.com/content/CVPR2021/html/Heitz_A_Sliced_Wasserstein_Loss_for_Neural_Texture_Synthesis_CVPR_2021_paper.html) |

Gaussian splatting fits one image and would reproduce the surroundings rather than make new grain, so it is not on the list.

## Dependency notices

Run `uv run --python 3.14 scripts/dependency-notices.py` to inventory the resolved Android and Rust dependency licenses and collect Rust notice texts under `local/`. The encoder's sRGB ICC profile was generated with Little CMS.
