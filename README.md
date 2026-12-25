# Grainlegit

<img src="docs/readme/icon-512.png" width="96" alt="Grainlegit app icon: grainlegit in cream serif type on grainy olive">

**Real film grain and real lens character, rendered live on your phone.**

Grainlegit doesn't lay a grain texture over your photo. It exposes the photo onto a simulated film negative, grows grain from dye clouds in each colour layer, and scans the result. All of this runs on the phone's GPU fast enough to follow your finger on a slider. Add an aperture-controlled lens look, all on the device, and your photos never leave the phone.

**[Download the latest APK](https://github.com/mir/grainlegit/releases/latest)** · Android 16 or later · built for Snapdragon 8 Elite Gen 5 (SM8850)

<p align="center">
  <img src="docs/readme/screen-film.webp" width="32%" alt="Grainlegit's Film tab: a railway landscape on Kodak Gold 200 with floating glass controls">
  <img src="docs/readme/screen-stocks.webp" width="32%" alt="The Film stock sheet showing live previews of Portra 400 and Gold 200 over the photo">
  <img src="docs/readme/screen-lens.webp" width="32%" alt="The Lens tab at f/1.4 with vignette, glow and softness">
  <br>
  <sub>Film, stock picker and Lens in Grainlegit 0.15 on a Xiaomi 17 Ultra.</sub>
</p>

## Why it looks real

Most grain effects lay a noise texture over a photo. Grainlegit works more like film does: the grain is what the picture is made of. To see why that matters, follow the light through a real piece of colour negative film.

### How grain appears in real film

<p align="center">
  <img src="docs/readme/film-layers.webp" width="640" alt="Colour film from the side: light enters from above through a blue-sensitive layer that makes yellow dye, a green-sensitive layer that makes magenta dye and a red-sensitive layer that makes cyan dye, on a clear plastic base. Each layer has large crystals above small ones.">
  <br>
  <sub>A simplified colour negative. The thin yellow band is a filter that keeps blue light out of the layers below.</sub>
</p>

Film is a clear plastic strip coated with gelatin. Scattered through the gelatin are crystals of silver halide, a compound of silver that reacts to light. Most are about 0.2 to 2 thousandths of a millimetre across. Colour film has three groups of layers, one each for blue, green and red light. Here is what happens inside one of them:

<p align="center">
  <img src="docs/readme/film-stages.webp" width="640" alt="Four sketches of the same patch of film. 1: scattered crystals, large and small. 2: some crystals, mostly large ones, have a dark speck after exposure. 3: the marked crystals are black silver, each inside a soft magenta cloud. 4: only the magenta clouds remain.">
</p>

1. **Crystals.** They land at random when the film is coated, and they come in many sizes.
2. **Exposure.** Light knocks a few silver atoms loose inside a crystal. As few as four together are enough to mark it. A big crystal catches more light, so it is more likely to be marked. The marks are far too small to see, and together they are called the *latent image*.
3. **Development.** The developer turns each marked crystal into solid silver and leaves the others alone. In colour film, the used-up developer then reacts with chemicals nearby and forms a small cloud of dye around the crystal.
4. **Bleach and fix.** These baths remove the silver and the leftover crystals. Only the dye clouds stay, each a few thousandths of a millimetre wide.

The result is a negative: more light makes more clouds, so bright parts of the scene end up dense and dark. A scan or a print shines light through it and turns the tones back round.

### Why we can see it

A single cloud is usually too small to see, even in a big print. What you notice is that the clouds are **scattered unevenly**.

<p align="center">
  <img src="docs/readme/why-grain.webp" width="640" alt="Evenly spaced clouds look like a flat tone from further away. The same number of clouds scattered at random looks mottled and grainy from further away.">
</p>

Think of rain on paving stones. Every stone gets about the same amount of rain, but never exactly the same number of drops. Film is like that too: in a plain blue sky, one tiny patch happens to get a few more clouds and its neighbour a few less. Your eye reads those small differences as grain.

The fewer clouds there are in a patch, the more the luck of the draw shows. With 100 clouds, the count typically varies by about 10%. With 10,000, it varies by about 1%. So anything that makes the clouds larger, or spreads fewer of them over the picture, makes grain easier to see.

### What controls the grain

<p align="center">
  <img src="docs/readme/film-formats.webp" width="640" alt="Super 16, 35 mm and 120 6×6 frames drawn to scale. For the same 30 cm wide print they are enlarged 24, 8.3 and 5.4 times, so the same clouds look largest from Super 16 and smallest from 120.">
</p>

- **Film stock.** Fast film needs big crystals to work in low light, and they make coarser grain. In the app: **Stock**.
- **Negative size.** A small negative is enlarged more, and its clouds with it. In the app: **Format**.
- **Development.** Developing for longer, called pushing, adds contrast and grain. In the app: **Development**.
- **Exposure.** Underexposed colour negative relies on its big, fast crystals and looks grainier. Extra exposure brings in the small ones and looks smoother, up to a point. In the app: **Exposure** in the Film tab.
- **The clouds themselves.** In real film, their size and strength are set by how it is made and developed. In the app you can change them directly: **Size**, **Dye per cloud**, **Coarse fraction**, and **Red / Green / Blue size**.

**Amount**, **Strength**, **Tone** and **Colour** go beyond what a film lab could do. They let you set the grain to taste.

Here is the effect of format and stock in the app:

<p align="center">
  <img src="docs/readme/grain-formats.webp" alt="100% crops of a headlight: the source, then Portra 400 on Super 16, 35 mm and 120 6×6, with grain shrinking as the format grows">
  <img src="docs/readme/grain-stocks.webp" alt="The same crop on 35 mm with Ektar 100, Portra 400, Gold 200 and Vision3 500T">
  <br>
  <sub>Top row: the source, then Portra 400 on Super 16, 35 mm and 120. Bottom row: Ektar 100, Portra 400, Gold 200 and Vision3 500T on 35 mm.</sub>
</p>

### How Grainlegit does it

<p align="center">
  <img src="docs/readme/app-grain.webp" width="640" alt="Four steps on a drawn sunset. 1: the photo. 2: its negative. 3: a close-up of random cyan, magenta and yellow clouds, dense where the sky is bright and sparse where the land is dark. 4: the finished scan with visible grain.">
  <br>
  <sub>The clouds and the grain are enlarged here so that you can see them.</sub>
</p>

1. **Expose.** The stock's tone curves turn the red, green and blue light of each pixel into a dye density for each layer. If your phone stored an HDR gain map with the photo, lowering the exposure brings back the highlights it holds.
2. **Develop.** A layer that forms a lot of dye holds back its neighbours, as in real colour film. That makes colours purer and edges a little crisper.
3. **Scatter clouds.** The app works out how many clouds that density needs, then draws a random count at every point of the film. Each layer gets its own mix of small and large clouds, and the mix shifts from large to small as exposure rises. Even unexposed film gets a few clouds, called fog, so pure black has a trace of grain too. In a 24-megapixel photo on 35 mm Portra 400, a mid-grey pixel holds dozens of overlapping clouds in each layer.
4. **Scan.** It adds up the clouds, works out how much light gets through, and inverts the negative into a photo.

Cloud sizes are set in thousandths of a millimetre on the film, which is why **Format** changes the grain as it would in a camera.

There are eight stocks: Kodak Portra 160, 400 and 800, Gold 200, Ektar 100, UltraMax 400, Vision3 500T and Fujicolor Superia X-TRA 400. Each has its own grain, tone curve and colour, based on scan measurements, published data and estimates. [How the stocks were calibrated](profiles/grain-calibration.md)

The settled preview and the full-resolution export use the same renderer and the same clouds, so what you see is what you save.

**What it simplifies.** Grainlegit simulates the finished dye clouds. It does not simulate the crystals or the latent image that lead to them, and it reduces the chemistry between the layers to one strength per stock, which is an estimate. How the grain changes with exposure follows Kodak's published curve for Vision3 500T, and the other stocks borrow its shape. In the deepest shadows the app keeps the grain well below that curve, because its scan shows shadows more openly than a real one and the full amount would look like noise.

## A lens you control with the aperture

A perfect lens would send all the light from one point of the scene to one point on the film. Older lenses let some of it go astray, and that is where their character comes from. The effects are strongest with the aperture wide open, because light then passes through the whole width of the glass. Closing the aperture blocks the outer rays, which cause most of the trouble.

<p align="center">
  <img src="docs/readme/lens-character.webp" width="640" alt="Four sketches. Vignetting: the lens barrel blocks part of a slanted beam. Glow and haze: haze and reflections inside the lens scatter light across the film. Softness: rays through the edge of the glass cross before they reach the film. Desaturation: red, green and blue each turn paler when white is added.">
</p>

- **Vignetting: dark corners.** Light for the corners enters at a slant, and the lens barrel blocks part of it. Even without a barrel, slanted light lands more weakly. Control: **Vignette**.
- **Glow and haze: halos and milky shadows.** Bare glass reflects about 4% of the light at every surface, and old lenses have few or no coatings to stop it. Over the years, oils from the lubricant can also settle on the glass as a thin haze. Both scatter light: some stays close to bright areas as a halo, and the rest spreads over the whole picture and lifts the blacks. Controls: **Glow** for the halos, which keep the colour of their light, and **Haze** for the veil. The veil takes its strength and colour from the light in the scene, so a bright sky washes out the shadows and a night street stays dark.
- **Softness: blurred detail.** Simple curved glass bends the rays at its edge too strongly, so they miss the focus. Other errors grow towards the corners of the picture. Control: **Softness**, which blurs the corners most. Wide open, the centre softens a little too.
- **Desaturation: paler colours.** The scattered light is a mix of everything in the scene, so it is often close to white. Added to a pure red, it gives a paler red. Controls: **Haze** pales the whole picture, and **Edge saturation** adjusts the colour towards the edges.

Two more controls complete the look. **Edge warmth** warms the centre and cools the edges. Real old lenses often have a warm tint from yellowed glass, but it covers the whole picture. **Ghosts** adds faint discs opposite the brightest highlight, like light bouncing between glass surfaces.

Open **Lens** and drag **Aperture** from f/5.6 toward f/1.4 to bring the effects in together, then adjust each one. Ghosts start at zero and appear only wider than f/2.8. The app is tidier than a real lens: at f/5.6 its default look is completely clean, while real haze and some corner darkening remain at any aperture. The lens works before the film, so grain stays crisp even where the lens softens the image.

<p align="center">
  <img src="docs/readme/lens-f56.webp" width="32%" alt="Railway landscape in Grainlegit's Lens tab at f/5.6 with no lens falloff">
  <img src="docs/readme/lens-f28.webp" width="32%" alt="The same landscape at f/2.8 with gentle corner falloff">
  <img src="docs/readme/lens-f14.webp" width="32%" alt="The same landscape at f/1.4 with stronger corner falloff and a warmer centre">
  <br>
  <sub>The same photo at f/5.6, f/2.8 and f/1.4.</sub>
</p>

## Everything else you need

- **Adjust:** crop, straighten, perspective, exposure, highlights, shadows, contrast, curves, white balance picker, colour and sharpening.
- **Crop with your fingers:** pinch to zoom, twist to straighten and drag to move the photo under the crop, or pull a corner to change its shape.
- **Liquid glass interface:** controls float over the photo as refracting glass, so more of the photo stays visible while you edit.
- **Hold to compare** with the original, pinch to zoom to 100%, and undo or redo any step.
- **Auto grain** ✦ picks a grain size that is just visible at your photo's size.
- **Recent edits** reopen with all their settings and the same grain. Edits made in 0.19 or earlier keep the look they were saved with. Tap **Update look** in the Film or Lens tab to switch one to the current film and lens, and undo to go back.
- **Swipe** left or right on the whole photo to move to the next or previous one.
- **Save** exports at full resolution, with your film settings stored in the file. **Save a copy** adds a JPEG to `Pictures/Grainlegit` and leaves your original alone. **Replace original** overwrites the photo with a JPEG and keeps its date, place and camera settings. Android asks you first, and it can't be undone.
- **Delete** removes the open photo from your phone, after Android asks you to confirm.

## Looks and prints

**Looks** has 20 ready-made combinations of film, lens and print, each previewed on your photo. A look leaves your crop and adjustments alone, and you can change everything it sets. The slider sets its strength, up to 150%. It moves the real settings that the look changes, each in proportion to how much the look changes it: a look with bright paper gets much brighter, and one without lens effects never gets any. You can see them change in the other tabs. Settings you changed yourself stay as you set them. At 0% a colour look leaves the photo as it was, and a black-and-white one only takes its colour.

New photos start with **Natural**: Portra 400 on soft paper. **Clean** is the plain scan without a print. Photos you edited before keep the look they had.

A scan runs from pure black to pure white. Paper doesn't: its black still reflects some light, its white is softer, and both have a tint. **Print** puts the picture on one of ten papers:

| Control | What it does |
| --- | --- |
| **Paper** | Soft, Warm, Gloss, Matte, Cinema and Silver keep colour. Fibre, Warm fibre, Platinum and Cyanotype don't. Strength runs from the bare scan at 0% through the paper at 100% to 150%. |
| **Contrast**, **Brightness** | Change the tones between the black and the white of the paper. |
| **Blacks** | From deep to faded. |
| **Tone** | From cool to warm. |

The papers were tuned by eye. They are not measurements of real ones.

**Black-and-white film:** Tri-X 400, T-Max 400 and T-Max P3200 are in the stock picker. With one of them selected, **Filter** puts a yellow, orange, red or green filter in front of the film, for example to darken a blue sky.

## Film controls

| Control | What it does |
| --- | --- |
| **Stock** | Swipe through live previews of your photo on each stock. Strength runs from neutral at 0× through the real stock at 1× and beyond, for a stronger look. |
| **Format** | Smaller formats show bigger grain. |
| **Exposure** | Over- or underexpose the negative. |
| **Amount**, **Size**, **Strength** | How much grain there is, how coarse it is, and how much contrast it has. |
| **Tone** | Move grain into the shadows or the highlights. |
| **Colour** | From neutral grain to red, green and blue speckle. |
| **Dye per cloud**, **Coarse fraction** | Harsher, clumpier grain at the same density. |
| **Red / Green / Blue size** | Grain size per colour layer, such as grainier skies. |
| **Development** | Push for more contrast and grain, or pull for a softer look. |

## Install

Download the APK from the [latest release](https://github.com/mir/grainlegit/releases/latest) and install it. It updates over any previous Grainlegit install. You need Android 16 or later with Vulkan 1.3. The release is tuned for Snapdragon 8 Elite Gen 5 (SM8850).

## For developers

Building, testing, releasing and the research notes are in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## License

[MIT](LICENSE) covers this project's original code and documentation. The starting files came from the Filmgrain project in `album-turkey` at base commit `23c65d1`. The profile calibration notes link to the external measurements. Scans, datasets and manufacturer documents stay at their sources. Third-party notices ship with each release.
