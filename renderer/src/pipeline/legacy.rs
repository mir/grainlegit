//! The film and lens model of app version 0.19, which old edits and exports keep.
//!
//! It works on the 8-bit photo, where the current model traces linear light. It has to render the
//! same bytes for ever, so change this file only to follow the code around it.

use super::{GrainCache, Image, Live, Pipeline, needs_balance};
use crate::edit::{Adjust, Edit, LensEffects};
use crate::emulsion;
use crate::gpu::{COLOR, Gpu, Kernel, Target, entry, sample, uniform, write};
use crate::lens::LensLight;
use crate::plate::PlateKey;
use crate::settings::Settings;
use wgpu::BindingResource as Resource;

/// Tone densities and saturation of a negative.
pub type Response = (Vec<[f32; 4]>, f32);

/// Reused by live renders for the graded source, the lens image and the half-size draft.
pub type Targets = [Option<Target>; 3];

pub struct Legacy {
    grade: Kernel,
    live: Kernel,
    halve: Kernel,
}

impl Legacy {
    pub fn new(
        gpu: &Gpu,
        adjust: &wgpu::ShaderModule,
        live: &wgpu::ShaderModule,
        live_layout: &[(u32, wgpu::BindingType)],
    ) -> Self {
        Self {
            grade: Kernel::new(
                gpu,
                adjust,
                "grade",
                &[
                    (0, sample(false)),
                    (1, write(COLOR)),
                    (2, uniform(size_of::<Adjust>(), false)),
                ],
            ),
            live: Kernel::new(gpu, live, "redevelop", live_layout),
            halve: Kernel::new(gpu, live, "halve", &[(0, sample(false)), (1, write(COLOR))]),
        }
    }
}

impl Pipeline {
    /// The photo after the adjustments and the lens, or nothing if they leave it as it is.
    pub(super) fn legacy_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        edit: &Edit,
        frame_size: [u32; 2],
        lens_light: Option<&LensLight>,
    ) -> Option<Target> {
        let graded = self.legacy_grade(encoder, image, &edit.adjust, None);
        self.gpu.flush(encoder);
        let effects = edit.lens_effects();
        if effects == LensEffects::default() {
            return graded;
        }
        let traced = self.lens.apply(
            &self.gpu,
            encoder,
            image,
            graded.as_ref().map_or(&image.source_view, |(_, view)| view),
            frame_size,
            effects,
            lens_light,
            self.gpu.color_target(image.extent),
        );
        self.gpu.flush(encoder);
        Some(traced)
    }

    pub(super) fn legacy_lens_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        overview: &Image,
        adjust: &Adjust,
    ) -> LensLight {
        let graded = self.legacy_grade(encoder, overview, adjust, None);
        let source = graded
            .as_ref()
            .map_or(&overview.source_view, |(_, view)| view);
        self.lens
            .prepare(&self.gpu, encoder, overview.extent, source, false)
    }

    fn legacy_grade(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        adjust: &Adjust,
        target: Option<Target>,
    ) -> Option<Target> {
        if *adjust == Adjust::default() {
            return None;
        }
        let (texture, output) = target.unwrap_or_else(|| self.gpu.color_target(image.extent));
        let uniform = self.gpu.params(adjust);
        self.legacy.grade.run(
            &self.gpu,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(&image.source_view)),
                entry(1, Resource::TextureView(&output)),
                entry(2, uniform.as_entire_binding()),
            ],
        );
        Some((texture, output))
    }

    /// Records a live frame; see [Self::encode_live].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn legacy_live(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
        half: wgpu::Extent3d,
    ) -> Result<(), String> {
        let film = &edit.film;
        let edge = frame_size[0].max(frame_size[1]);
        let extent = image.extent;
        let lens_effects = edit.lens_effects();
        let cache = image
            .grain
            .as_ref()
            .filter(|cache| cache.covers(film, frame_size, seed));
        let [graded_target, lens_target, half_target] = &mut image.legacy_targets;
        let reuse = |target: &mut Option<Target>, extent| {
            target
                .get_or_insert_with(|| self.gpu.color_target(extent))
                .clone()
        };
        let graded_target = reuse(graded_target, extent);
        let lens_target =
            (lens_effects != LensEffects::default()).then(|| reuse(lens_target, extent));
        let half_target = cache.is_none().then(|| reuse(half_target, half));

        let graded = self.legacy_grade(encoder, image, &edit.adjust, Some(graded_target));
        let source = graded.as_ref().map_or(&image.source_view, |(_, view)| view);
        let lens_image = lens_target.map(|target| {
            self.lens.apply(
                &self.gpu,
                encoder,
                image,
                source,
                frame_size,
                lens_effects,
                lens_light,
                target,
            )
        });
        let exposed = lens_image.as_ref().map_or(source, |(_, view)| view);

        let response = |film: &Settings| match cache {
            Some(GrainCache {
                film: same,
                response: Some(response),
                ..
            }) if same == film => response.clone(),
            _ => emulsion::negative_response(film),
        };
        let (mut densities, saturation) = response(film);
        let (before, saturation_before) = match cache {
            Some(cache) => response(&cache.film),
            None => (densities.clone(), saturation),
        };
        densities.extend(before);
        let densities = self.gpu.buffer(
            "tone densities",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&densities),
        );
        let (prints, print_saturation, curves) = self.print(film);
        let mut settings = Live {
            curve: emulsion::scan_curve(),
            grain_colour: film.grain_colour as f32,
            grain_strength: film.grain_strength as f32,
            grain_tone: film.grain_tone as f32,
            dye_contrast: 1.0,
            saturation,
            saturation_before,
            balanced: u32::from(needs_balance(film)),
            counts: 1,
            has_mean: 1,
            draft: 0,
            fog: 0.0,
            row_scale: 0.0,
            prints,
            print_saturation,
            unused: [0; 3],
        };
        let (exposed_before, formed, mean) = if let Some(cache) = cache {
            // Development scales the dye in each cloud by 2^(development / 3).
            settings.dye_contrast =
                ((film.development - cache.film.development) / 6.0).exp2() as f32;
            settings.counts = u32::from(cache.counts);
            settings.has_mean = u32::from(cache.mean.is_some());
            let mean = cache.mean.as_ref().unwrap_or(&cache.formed);
            (&*cache.exposed, cache.formed.clone(), mean.clone())
        } else {
            let (_, halved) = half_target.as_ref().expect("half-size target");
            self.legacy.halve.run(
                &self.gpu,
                encoder,
                half,
                &[
                    entry(0, Resource::TextureView(exposed)),
                    entry(1, Resource::TextureView(halved)),
                ],
            );
            let half_edge = edge.div_ceil(2);
            let plate = |mean| {
                self.plates
                    .get(&self.gpu, PlateKey::new(half_edge, film, false, mean))
            };
            let (formed, mean) = self.plates.expose(
                &self.gpu,
                encoder,
                half,
                image.origin.map(|value| value / 2),
                halved,
                seed,
                true,
                &plate(false),
                Some(&plate(true)),
            )?;
            settings.dye_contrast = emulsion::half_size_contrast(edge, film);
            settings.draft = 1;
            (exposed, formed, mean.expect("grain-free draft"))
        };
        let uniform = self.gpu.params(&settings);
        self.legacy.live.run(
            &self.gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(exposed)),
                entry(1, Resource::TextureView(exposed_before)),
                entry(2, Resource::TextureView(&formed)),
                entry(3, Resource::TextureView(&mean)),
                entry(4, uniform.as_entire_binding()),
                entry(5, densities.as_entire_binding()),
                entry(6, Resource::TextureView(&image.output_view)),
                entry(7, curves.as_entire_binding()),
            ],
        );
        Ok(())
    }
}
