# How Grainlegit works

This page follows a photo through the app: what each step imitates, which numbers behind it were measured, and which are estimates. The [README](../README.md) has the short version, and [Developing Grainlegit](DEVELOPMENT.md) is about the code.

- [The path of a photo](#the-path-of-a-photo)
- [Film](#film) and [where grain comes from](#where-grain-comes-from)
- [A lens with flaws](#a-lens-with-flaws)
- [A print on real paper](#a-print-on-real-paper)
- [Prints on cloth](#prints-on-cloth)
- [Years behind glass, in an album or in the sun](#years-behind-glass-in-an-album-or-in-the-sun)
- [Silver that stays](#silver-that-stays)
- [Prints made with iron](#prints-made-with-iron)
- [How fast it is](#how-fast-it-is)
- [What is real and what isn't](#what-is-real-and-what-isnt)

## The path of a photo

<p align="center">
  <b>Photo</b> → Adjust → Lens → Negative → Grain → Enlarger → Paper → <b>JPEG</b>
</p>

The order matters, and it is the order of a real camera and darkroom. The lens blurs the light *before* it reaches the film, so grain stays crisp in a soft corner. The paper comes *after* the grain, so the grain is printed with the picture and fades with it.

You can also skip the darkroom. Without a paper, the negative is scanned, for a clean picture from pure black to pure white.

The preview and the full-size export use the same renderer and the same clouds. What you see is what you save.

## Film

![Eight crops of a blue shutter and a white wall. Top: the photo, then Portra 400 on Super 16, 35 mm and 120, with finer grain each time. Bottom: Ektar 100, Gold 200, Vision3 500T and T-Max P3200 on 35 mm](readme/grain.webp)

<p align="center"><sub>Small parts of a 25-megapixel picture, enlarged. Top: the same film on three negative sizes. Bottom: four films on 35 mm.</sub></p>

| Film | Where the strength of its grain comes from |
| --- | --- |
| **Ektar 100** | Measured on two film scans |
| **Gold 200** | Measured on raw captures of negatives |
| **Vision3 500T** | Kodak's granularity curves |
| **Superia X-TRA 400** | Fujifilm's published granularity |
| **Portra 160, 400, 800** and **UltraMax 400** | Estimated from Kodak's Print Grain Index |
| **Tri-X 400**, **T-Max 400**, **T-Max P3200** | Kodak's published granularity |

The [calibration notes](../profiles/grain-calibration.md) have the numbers, sources and method.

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

![A market stall on Tri-X 400 without a filter, with a red filter that makes the tomatoes almost white, and with a green filter that makes them almost black](readme/filters.webp)

A coloured filter lets its own colour through and holds back the others. A red one turns tomatoes pale and blue skies dark. A green one does the opposite to the tomatoes and lightens leaves. Yellow and orange are the milder choices for skies.

### Pushing the film

Film that stays in the developer for longer gets more contrast and coarser grain. Photographers do that on purpose when there is little light, and call it pushing. **Development** goes two stops either way.

<p align="center">
  <img src="readme/film-measured.webp" width="640" alt="Two charts. Left: contrast by development. The lines of the app pass the dots measured on Portra 800 and Tri-X, about 1.2 times at one stop and 1.3 times at two. Right: the seven curves of a silver paper, from the gentle grade 00 to the steep grade 5">
</p>

The effect is smaller than its reputation. Kodak's own curves for Portra 800 get about 1.2 times as steep with a push of one stop, and 1.3 times with two. Tri-X gets 1.27 times as steep with two. The other films borrow these numbers. The chart on the right belongs to the [paper](#a-print-on-real-paper).

## Where grain comes from

Film doesn't have pixels. To see what it has, follow the light into a strip of colour negative.

<p align="center">
  <img src="readme/film-layers.webp" width="640" alt="Colour film from the side: a blue-sensitive layer that makes yellow dye, a green-sensitive layer that makes magenta dye and a red-sensitive layer that makes cyan dye, on a clear plastic base. Each has large crystals above small ones">
</p>

Three groups of layers record blue, green and red light. Each is full of silver halide crystals, most of them about 0.2 to 2 thousandths of a millimetre across.

<p align="center">
  <img src="readme/film-stages.webp" width="640" alt="The same patch of film in four stages: scattered crystals, some marked by light, the marked ones turned to black silver inside magenta clouds, and finally only the clouds">
</p>

1. **Crystals** land at random when the film is coated, in many sizes.
2. **Exposure** marks some of them. As few as four silver atoms are enough. Big crystals catch more light, so they are marked more often.
3. **Development** turns the marked crystals into silver, and a small cloud of dye forms around each.
4. **Bleach and fix** wash the silver away. Only the dye clouds stay, unless someone [skips the bleach](#silver-that-stays).

So a colour photo on film is a pile of tiny, soft, randomly placed clouds. One cloud is usually too small to see. What you notice is that they are **scattered unevenly**.

<p align="center">
  <img src="readme/why-grain.webp" width="640" alt="Evenly spaced clouds look like a flat tone from further away. The same number scattered at random looks grainy">
</p>

Think of rain on paving stones. Every stone gets about the same amount, but never the same number of drops. The fewer the drops, the more the luck shows: 100 clouds in a patch typically vary by about 10%, and 10,000 by about 1%.

That one idea explains most of what photographers know about grain:

- **Fast film is grainier.** It needs big crystals to work in low light, so fewer of them make up the picture.
- **Small negatives are grainier.** They are enlarged more, and their clouds with them.
- **Underexposed negatives are grainier.** They rely on the few big crystals that caught enough light.

<p align="center">
  <img src="readme/film-formats.webp" width="640" alt="Super 16, 35 mm and 120 frames drawn to scale. For the same 30 cm wide print they are enlarged 24, 8.3 and 5.4 times">
</p>

### What the app does with it

<p align="center">
  <img src="readme/app-grain.webp" width="640" alt="A drawn sunset in four steps: the photo, its negative, a close-up of random cyan, magenta and yellow clouds, and the finished scan">
  <br>
  <sub>The clouds and the grain are enlarged here so that you can see them.</sub>
</p>

1. **Expose.** The film's tone curves turn the light of each pixel into a dye density for each layer. If your photo has an HDR gain map, a lower exposure brings back the highlights it holds.
2. **Develop.** A layer that forms a lot of dye holds back its neighbours, as in real film. Colours get purer and edges a little crisper.
3. **Scatter.** The app works out how many clouds that density needs and draws a random count at every point. The mix shifts from large clouds to small ones as exposure rises. A mid-grey pixel of a 24-megapixel photo on 35 mm Portra 400 holds dozens of overlapping clouds in each layer.
4. **Shine light through it.** It adds up the clouds and works out how much light gets through. A scan inverts that. A [print](#a-print-on-real-paper) lets it expose the paper.

Clouds are measured in thousandths of a millimetre on the film, not in pixels. That is why **Format** changes the grain as it would in a camera.

## A lens with flaws

![The same picture at f/5.6, f/2.8 and f/1.4. The corners get darker and softer as the aperture opens](readme/apertures.webp)

A perfect lens sends all the light from one point of the scene to one point on the film. Old lenses let some of it go astray, most of all wide open. Drag **Aperture** from f/5.6 towards f/1.4 to bring the flaws in together, then adjust each one.

<p align="center">
  <img src="readme/lens-character.webp" width="640" alt="Four sketches: the lens barrel blocks slanted light, haze and reflections scatter light, rays through the edge of the glass miss the focus, and stray white light makes colours paler">
</p>

| Control | What it imitates |
| --- | --- |
| **Vignette** | The barrel blocks light that enters at a slant, so corners get darker. |
| **Glow** | Light scatters close to bright areas and forms a halo in their colour. |
| **Haze** | Stray light spreads over the whole picture and lifts the blacks. It comes from the scene, so a bright sky washes out shadows and a night street stays dark. |
| **Softness** | Rays from the edge of the glass miss the focus. Corners blur most. |
| **Saturation**, **Warmth** | Change colour towards the edges. |

At f/5.6 the default lens is completely clean.

## A print on real paper

![The same door and wall on four papers, enlarged. Gloss is smooth, with a faint reflection in its black. Cinema has fine pebbles. Matte has a finer grain and a greyer black. Platinum is brown and soft](readme/paper-surfaces.webp)

<p align="center"><sub>A piece of a print about 19 mm wide. The blacks are different because the surfaces are.</sub></p>

A screen makes black by switching off. Paper can't. Its deepest black still mirrors some of the light in the room, its white is only as bright as the sheet, and light wanders around inside it. Those small losses are much of what makes a print feel like an object, so the app follows the light through all of them:

<p align="center">
  <img src="readme/print-stages.webp" width="640" alt="Four sketches: an enlarger shines through a grainy negative onto a paper with three layers; the curve of the paper is gentle in the highlights, steep in the middle and level in the blacks; light crosses the dyes, scatters in the white base and comes back, some of it after a bounce; a polished surface mirrors the lamp away from the eye and a rough one partly into it">
</p>

1. **The enlarger** shines a halogen lamp through the negative, grain and all. Each wavelength passes the orange mask and the dyes of Kodak Portra 400, and exposes the layers of the paper that are sensitive to it.
2. **The paper develops.** Every layer turns its light into dye, or silver, along the curve of a real paper: gentle in the highlights, steep in the middle, and level in the blacks. Colour papers follow Kodak Portra Endura, with a curve for each layer, and silver papers the seven grades of Ilford Multigrade FB Classic. It has a grain of its own, far finer than the film's.
3. **Light falls on the print.** It passes the dyes, scatters in the white base, and passes them again on its way out. Some of it bounces inside the gelatin and makes another round. That makes colours deeper than on film, and fine detail a little softer.
4. **The surface mirrors the lamp.** A polished sheet sends the reflection away from you, so its black is deep. A rough one sends some of it everywhere, so its black is grey. The relief of the paper shows as faint glints, most of all in the shadows.

### How the sheet is made

The texture isn't an image laid over the photo. Each print gets a sheet of its own, made in the steps of a paper mill:

1. **Fibres settle.** Cotton fibres fall at random places and angles.
2. **The sheet is pressed.** Felt leaves its pattern in it, and the press flattens what stands out.
3. **It is coated.** On colour paper, plastic fills the gaps and a roller stamps the surface. On fibre paper, baryta fills them, and the gelatin ripples as it dries. For platinum, a brush spreads the solution on the bare sheet, and thirstier parts take up more.

What is too fine to see at your zoom still counts: it makes the surface duller by just as much.

| Papers | |
| --- | --- |
| **Gloss**, **Matte**, **Cinema** | Colour papers with different tints, contrast and surfaces. All can [keep their silver](#silver-that-stays) |
| **Fibre** | Black-and-white silver paper with a slight sheen |
| **Platinum** | [Made with iron and sunlight](#prints-made-with-iron) instead of silver. The image lies in the fibres of a rag paper: matte, soft and textured |
| **Cotton**, **Linen**, **Wool** | [Cloth](#prints-on-cloth), in colour |

| Control | What it does |
| --- | --- |
| **Material** | The paper or cloth of the sheet. Its **Strength** goes from the bare scan to 150%. |
| **Contrast** | The grade of the paper. On **Fibre** it goes from 00 over 2 in the middle to 5. Middle grey stays where it is. |
| **Brightness** | How long the enlarger's lamp is on. Less light makes a brighter print. |
| **Blacks** | From deep to faded. |
| **Tone** | From cool to warm, like the colour filters of an enlarger. |
| **Press** | For platinum: from smooth, between hot plates, to rough. |
| **Brushwork** | For platinum: how much the patches and strokes of the coating show. |
| **Pattern depth**, **Pattern size** | For **Matte** and **Cinema**: the pattern that a roller pressed into their plastic. **Gloss** is too smooth to have one. |
| **Ripples**, **Ripple size** | For **Fibre**: the waves in gelatin that dried in the air. |
| **Fine tooth** | For **Fibre**: the finer grain of the surface under the ripples. |
| **Felt marks**, **Felt size** | For platinum: what the felt left in the wet sheet. |
| **Fibres** | For platinum: how much single fibres of cotton stand out. |
| **Surface** | From matte to polished. |
| **Silver grain**, **Metal grain** | For **Fibre** and platinum: what the picture is made of, seen from very close by. At normal print sizes you will hardly see it, as in real life. The dyes of colour paper are finer still, so they have no control. |
| **Dust & scratches** | How much lies on the print, from none to five times the usual. More of it is added between what was there, in larger pieces. On platinum and cloth it is only **Dust**. |
| **Print size** | From 10 cm to 1 m. On a small print, the paper's texture and blur are larger next to the picture. On a large one, the picture is sharper. |

## Prints on cloth

![The same edge of an awning on three fabrics, enlarged. Cotton is an even grid. Linen has thick and thin threads. Wool is a felt of short, curly fibres](readme/cloth-weaves.webp)

<p align="center"><sub>A piece of a print about 19 mm wide, on cotton, linen and wool.</sub></p>

These are not photos of cloth laid over yours either. Each one is made the way the real one is, flaws included:

- **Cotton** is a tight, plain weave. Its yarn is a little uneven, with a few tiny knots.
- **Linen** is a little coarser, and its weave is dense. Flax never splits evenly, so threads grow thick and thin, and slubs push their neighbours aside.
- **Wool** is woven, then felted. Short, curly fibres lie in all directions and hide nearly all of the weave. Fibres of many colours were mixed for it, never quite evenly, so it is a little cloudy.

No sheet is quite straight. Cloth hangs a little askew, its weft bows, and some parts are stretched more than others. Nobody ironed it either, so it has soft wrinkles, broader ones in wool. The picture lies on that sheet, so straight lines bend a little where they cross a wrinkle, as if you looked from slightly aside. Every print gets a sheet of its own.

On cloth, ink also runs along the threads, so outlines get slightly ragged, most of all on linen. Threads and even single fibres differ a little in colour, and linen has a few flecks of straw.

The dye lies in the threads, so these prints are softer and their blacks greyer than on glossy paper. **Surface** and **Print size** work as on paper, and **Relief** is how strong the texture of the whole sheet is. There is no grain, since cloth has no emulsion.

Each material has its own controls for how it was made. At 1× it is an ordinary piece.

| Control | On | What it changes |
| :-- | :-- | :-- |
| **Thread size** | Cotton, linen | From a fine cloth to a coarse one. |
| **Uneven yarn** | Cotton, linen | How much threads vary in thickness and dye. |
| **Slubs** | Linen | Thick places in the yarn. |
| **Neps** | Cotton | Tiny pale knots. |
| **Gaps** | Linen | How dark it is between the threads. |
| **Straw** | Linen | Flecks of straw left in the flax. |
| **Stretch** | Cotton, linen | How far the cloth is pulled out of shape. |
| **Ink bleed** | Cotton, linen | How far the picture runs along the threads. |
| **Fluff** | Wool | How much brushed fibre covers the weave. At zero, the weave is bare. |
| **Fibre length**, **Curl** | Wool | The shape of the fibres. Above 1×, **Curl** also gathers them in ringlets a few millimetres wide. |
| **Tangle** | Wool | From combed one way to all directions. |
| **Fibre colours** | Wool | How much single fibres differ in colour, and how cloudy the wool is. |
| **Pills** | Wool | Little balls of fibre, as on a worn jumper. |
| **Wrinkles** | All three | From ironed flat to crumpled. |

## Borders, edges and folds

![The same corner of a print on eight materials, enlarged. Gloss, Cinema, Matte and Fibre have a clean cut edge with a rubbed spot, dust and a few hairs. Platinum has a soft, ragged edge and a gently bent corner. Cotton and linen have a fringe, and wool a soft edge. Each throws a shadow to the lower right](readme/lamp-corners.webp)

A print is an object, and it can look like one. **Border** in the Table tab leaves some of the sheet bare around the picture, and shows the sheet's edge and its shadow on what it lies on. Nothing is quite straight: the picture sits a little off the middle, and the sheet a little askew. Most looks come with a border, at the middle of the slider. Vivid, Cinema and Portrait are cut to the picture. At zero, all of this is off: the picture has no edge and no table, and folds only show inside it.

A warm lamp stands beside every print, a little above it on the left. It brings out the texture of the sheet, and the sheet throws a soft shadow that is wider where a corner lifts off the table. There is some dust and a few hairs, and the print looks as if it was carried around. What that does depends on the material. Glossy paper mirrors the window and shows fine scratches. Matte paper hides most of both. The coating of fibre paper cracks where a corner was bent. Platinum paper has no coating to scratch, and cloth neither scratches nor keeps a bent corner, but hairs cling to it, most of all to wool. All of it is generated, not taken from a picture, so no two photos have the same. **Dust & scratches** and **Wear marks** set how much there is. Each look has its own amount, and some have none. Prints that you saved before keep their old light until you tap **Older light**.

What the edge looks like depends on the sheet:

- **Paper on plastic and fibre paper** are cut straight.
- **Platinum paper** has the rough edge of a handmade sheet.
- **Cotton and linen** fray. Close to the cut, the threads beside it fall out. Those across it stay as a fringe: they lean together in clumps and come undone at their ends. Here and there a long one came out and curls beside the edge.
- **Wool** hardly frays. A mist of short fibres softens its edge, and a few longer hairs stick out.

The sides also show that the print was handled, with up to ten short tears and rubbed places. Paper parts into its layers beside a tear, and where it is rubbed, its inside shows. Cloth tears along its threads and loses more of them where it is worn, and wool wears back. **Wear marks** sets how many there are, up to fifteen, and how far the corners are bent. **Bent corners** changes the corners alone. Cloth is too limp for them. More of them join those that are there. They never reach the picture.

Every tap on a look makes another print on another sheet: wrinkles, threads, ripples and brush strokes are new, and marks, dust, tears, bent corners, folds and the damage of years are in other places. The grain of the film stays, since the negative is the same. A tap on the look that you already have changes nothing else, and undo brings the last print back. In between, all of it stays where it is, also while you move a slider.

**Big tears** do. The slider sets how many there are, from none to four, **Tear depth** how far they reach into the print, **Tear width** how far they gape, and **Torn edge** how much of the inside of paper shows beside them. Cloth has no such edge. A border that you add to a photo without a look comes with one. Every stop that you pass, and every new drag, tears the sheet in other places and other ways, so move it until you like them. Tears never cross each other. They stay as you leave them. Paper tears along a ragged line and shows its inside on the side that was pulled. The others stretch before they give way, and stay open. Linen and cotton tear along their threads, and now and then cross to another one close by. Broken threads hang into the gap, and near its end some still hold. Wool is felted, so no thread leads the tear, and loose fibres reach across it. Past the end of the tear, the pull leaves a few soft, uneven creases, though hardly any in wool.

Nothing is missing from torn paper, so the two sides of a tear nearly meet. But what held the sheet flat is gone. Each side curls by itself, like paper that was on a roll, and catches the light in its own way. Stiff paper curls most, and wool hardly does.

While you move **Border**, a small picture shows a corner of the sheet, with a tear and a rubbed place if the print has wear marks. Your print has its own. **Big tears** shows a tear, and the sliders for folds show a fold, from close by.

**Border style** shows how the print was made. On fibre paper, it is the black line of a film carrier that was filed open, so that light passed the clear film around the picture. On platinum paper, it is the strokes of the brush that coated the sheet.

**Behind** is the table that the print lies on. It is off-white at first.

| Control | What it does |
| --- | --- |
| **Brightness** | From black to white. |
| **Temperature** | From a cool grey over a plain one to a warm one. |
| **Colour** | How much colour is in it, from none to a strong paint. |
| **Hue** | Which colour that is. It waits until there is some **Colour**. |

The slider shows the colours that you can get. Like the border, the table stays when you choose another look.

**Folds** has a fold in half, one in quarters, and a random diagonal one, which mostly takes off a corner. Choose the same fold again to get another one. Every sheet but wool can be folded. A folded print does not lie flat again, so lines have a slight kink at the fold.

| Control | What it does |
| --- | --- |
| **Fold thickness** | How wide the fold is, compared with what is usual for the sheet. |
| **Fold wear** | From fresh to torn. The emulsion of paper cracks and flakes off before the sheet splits, first at its edge and where folds cross. Cloth loses its ink where threads are highest, and then the threads break one by one. |

The sizes of all this are estimates, chosen by eye.

## Years behind glass, in an album or in the sun

**Aging** in the Table tab says how a print was kept, and **Age** for how long. Gloss, Matte, Cinema and Fibre stick to glass and crack in albums, which takes gelatin on a smooth base. Cotton, linen and wool get old in one way, in the sun and the damp, so they have no **Aging**: **Age** is always there, and at zero they are new. Platinum paper does neither. Damage does not fade in. The app works out once for a photo *when* what happens to each place, and the slider only moves through that time: spots appear, grow and join. Tap the same choice again for damage in other places.

**Stuck to glass.** In damp air gelatin gets soft and sticks where the print is closest to the glass. The contact spreads, quickly at first and then ever more slowly. There the surface takes on that of the glass: gloss gets duller, matte gets smoother, and the pebbles of Cinema are pressed flat. What stuck for long enough tears off with the glass, from the middle of the spot. The layers go from the top down, cyan, then magenta, then yellow, so the hole has a thin rim of red and yellow. The rest of the picture stays as it was.

**Old album.** One thing leads to the next:

1. *Air* gets in between the pages from the sides, and is used up on its way. How far it gets goes with the root of the gap, and pages bend in long waves, so the edge yellows unevenly. Dyes fade there too, cyan first. In a silver print the image turns brown.
2. *Damp* comes from one side, more than once. Each time it stops where as much dries off as follows, and leaves a brown line there.
3. *Cracks* come from swelling and drying, because the gelatin shrinks and its base does not. They run in from the edge at right angles, each keeps others away, and later ones cross from one to the next.
4. *Pieces* with cracks all around them curl up, and come off one by one as the damp loosens them.

**Cloth in the sun and the damp.** Something covered most of the cloth, and one side stayed free:

1. *Sun* fades the ink, all colours nearly alike and magenta a little more. The cover was moved now and then, and each of its places left a soft edge. Cotton and linen are bleached, so linen loses its straw colour. Wool is bleached a little at first and then turns yellow.
2. *Damp* runs in along the threads, each by itself, so its front is ragged. Ink bleeds where it was wet. In cotton and linen it leaves a brown line where it stopped, and mildew follows. Wool has no such line. The cloth puckers beside what shrank.
3. *Threads* that lay in the sun get weak, damp ones sooner. They break one by one at their weakest places. Those along the side go first, and those across them hang out as a fringe. Wool gets thin until there are holes. Without a border, none of the cloth is lost.

| Control | What it does |
| --- | --- |
| **Age** | How long the print was kept like that, from new to as bad as it gets. |
| **Yellowing depth** | How far the yellow of an album goes in. At zero it stays at the very edge, and the picture keeps its colours. At the other end all of it is yellow. Cracks, tide lines and missing pieces do not depend on it. |
| **Fading depth** | The same for the sun on cloth. Damp and broken threads do not depend on it. |

The laws are those of diffusion, of water in paper and of thin layers that crack. How the air gets in follows a study of [glass plates that lay in stacks](https://cool.culturalheritage.org/jaic/articles/jaic41-02-002_indx.html). That wool is first bleached and then yellowed is from [a study of 1968](https://journals.sagepub.com/doi/abs/10.1177/004051756803800711), and the brown line in wet cotton from [a review of water stains](https://cool.culturalheritage.org/jaic/articles/jaic22-02-001.html). That dyes and paper yellow by the same law is an assumption, and the rates, sizes and colours were chosen by eye.

## Silver that stays

![The same picture three times on Cinema paper. From left to right more silver stays in it: the shadows get blacker, the contrast rises and the colours turn paler, while the white wall stays the same](readme/silver.webp)

A colour print makes its picture twice: once in silver, and once in dye around it. The bleach then removes the silver. Skip it, and a black-and-white picture stays on top of the colour one. Film labs have sold this look to cinemas for decades as *bleach bypass*.

<p align="center">
  <img src="readme/silver-stages.webp" width="640" alt="Two sketches. Left: three layers of a colour paper with clouds of dye, and the same layers with black grains of silver inside the clouds. Right: silver adds almost no density in white, and most in black">
</p>

The look **Silver** keeps all of it. Silver is neutral, so it adds density without adding colour. The print gets less light to make up for it, which keeps middle grey and leaves the dyes with less to do. That is why the colours turn pale.

The amount comes from the lab Deluxe, which published how much silver its processes leave in the deepest black of a cinema print: with a full bypass, 0.44 of density for each 1.0 of dye. Nobody seems to have measured it for paper, so there it is an estimate.

## Prints made with iron

![Three prints of a village market: platinum in warm greys, palladium a little browner, and palladium on dry paper, browner still](readme/iron.webp)

Platinum prints are older than film. They have no crystals and no layers: just paper soaked with an iron salt, and sunlight. A curve borrowed from colour paper can't look like that, so the app simulates their chemistry instead.

<p align="center">
  <img src="readme/iron-stages.webp" width="640" alt="Four sketches: ultraviolet light shines through a negative onto paper coated with an iron salt; light turns iron(III) into iron(II), which makes platinum metal; in a shadow the image is dense at the top of the coating and blocks the light, in a highlight the light goes deep; the curves of platinum and palladium rise more slowly than that of colour paper">
</p>

1. **The paper lies under the negative, in ultraviolet light.** It needs far more light than an enlarger has, so the negative is copied to the size of the print first. The copy gets just the contrast that the paper needs.
2. **Light changes the iron, and the iron makes the image.** Iron(III) becomes iron(II), which turns a salt of platinum or palladium into fine metal.
3. **The image shades itself.** It forms while the light is still on, first at the top of the coating. Where it is dark, less light reaches the iron below, so shadows slow down while highlights catch up.
4. **That gives a long scale.** Colour paper goes from white to black over about 17 times more light. Platinum takes about 40 times, and palladium about 140.

The coating also soaks into the fibres unevenly. A little light always comes back from between them, which keeps the blacks soft.

| Control | What it does |
| --- | --- |
| **Palladium** | From pure platinum to pure palladium, which is softer and a little browner. |
| **Humidity** | How damp the platinum paper is under the light. In dry paper the metal grains stay tiny and look brown, and most of them form only in the developer. In damp paper they grow large and neutral while the light is on, and shade more. |
| **Tone** | Makes the metal warmer or cooler. |

### How close it is

<p align="center">
  <img src="readme/iron-measured.webp" width="640" alt="Two charts. Left: density by exposure for platinum and palladium, where measured dots lie on the simulated lines. Right: the exposure range of palladium and platinum rises with the humidity of the paper, and the lines pass close to the measured dots">
</p>

The chemist Mike Ware has printed step tablets with these processes and published how dark each step became. The constants of the model, and the speed of each paper, were fitted to his curves. It stays within 0.035 of their density.

The chart on the right is the better test. From his figures for how much of the image forms in the light, the model works out how humidity changes the range of the paper. It lands within 0.2 log units of what he measured.

The colour of platinum agrees with instrument readings of the darkest parts of old prints. The source is his book [*Platinomicon*](https://www.mikeware.co.uk/downloads/Platinomicon.pdf).

## How fast it is

Measured on a Xiaomi 17 Ultra with synthetic photos and simulated fingers, during the work on 0.23 to 0.31. Rows with a star were measured before sliders had charts, which add some work to each frame.

| What | Result |
| --- | --- |
| Sliders, without a paper | 120 frames per second |
| Sliders, with a full look | 80 to 120 frames per second |
| Sliders that weave cotton again | about 50 frames per second |
| Sliders that brush wool again | about 20 frames per second |
| The simulated print, on colour paper | 0.8 ms of GPU time per frame |
| The Print size slider* on Platinum, which makes a new sheet of fibres at each step | about 60 frames per second, with 9 ms of GPU time per frame for the print |
| Saving a 19.5 MP photo on Platinum | 1.8 s |
| Strength of a look on paper, with its border and wear | 7.8 ms for a usual frame, and up to 26 ms when the sheet changes |
| The same on cotton | 12 ms, and up to 45 ms |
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
- **Cloth is partly judged by eye.** The spacing of linen and cotton threads was measured on scans of real cloth. How strongly a gap darkens is an estimate.
- **The lamp, dust and marks are chosen by eye.** So is how each material reacts to them. Nothing about them was measured.
- **Bleach bypass borrows from cinema film.** Its amount is measured there, but not on paper, and its grain is a guess.
- **There is no cross-processing.** We found no measurements of slide film in the wrong developer, so it would only be a filter.
- **Platinum follows its chemistry, but not all of it is measured.** The browns in the middle tones come from photographs of step tablets. Substances don't move between neighbouring points of the paper.
- **Yellow-greens turn golden in the highlights.** Red and green both reach the flat end of the paper's curve there. Other colour couplers in the film would hardly change it: the best we found turned the average error from 7.9° of hue to 7.3°, and made all colours paler. Clean avoids it.
