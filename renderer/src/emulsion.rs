//! The physics of film: dye clouds, tone curves and layer coupling, as tables for the shaders.

use crate::settings::Settings;
use serde::Deserialize;
use std::sync::LazyLock;

const POPULATIONS: usize = 6;
const ALIAS_SIZE: usize = 128;
const ALIAS_THREADS: usize = 4;
pub const MAX_HALO: usize = 256;
pub const PRINT_SEED_MASK: u64 = 0xd1b54a32d192ed03;

/// Rows of a negative's grain tables. In the current film model they are spaced evenly in the square
/// root of density, which spends them on the toe, where the grain changes fastest.
pub const ROWS: usize = 256;
/// Nodes of the table that turns coupled density into the density of each layer.
pub const RESPONSE_NODES: usize = 512;
const DENSITY_NODES: usize = 14;
/// Stops from middle grey of the first and last node of `layer_shift_ev`.
const SHIFT_STOPS: [f64; 2] = [-6.0, 6.0];
const SHIFT_NODES: usize = 13;
/// Middle grey in linear light.
const GREY: f64 = 0.18;

#[derive(Deserialize)]
struct Profiles {
    negative: Material,
    negative_stocks: Vec<Material>,
    paper: Material,
    film: Material,
    /// Net densities of the nodes of [Material::dye_load_by_density] and `coarse_shift`.
    density_nodes: [f64; DENSITY_NODES],
    /// Change of the coarse fraction's log-odds with density.
    coarse_shift: [f64; DENSITY_NODES],
}

/// The negatives of app version 0.19, which older edits and exports keep.
#[derive(Deserialize)]
struct FirstNegatives {
    negative: Material,
    negative_stocks: Vec<Material>,
}

#[derive(Clone, Copy, Deserialize)]
struct Material {
    image_density_range: f64,
    #[serde(default)]
    exposure_knee: f64,
    #[serde(default)]
    shoulder_range: f64,
    #[serde(default)]
    exposure_midpoint: f64,
    #[serde(default)]
    contrast: f64,
    #[serde(default)]
    development_sensitivity: [f64; 3],
    #[serde(default)]
    exposure_balance_ev: [f64; 3],
    #[serde(default = "one")]
    saturation: f64,
    fog_density: f64,
    /// Density of the randomly developed fog in each layer, which the scan subtracts on average.
    #[serde(default)]
    fog_grain: f64,
    /// Dye per cloud by density, relative to the loads in `layers`.
    #[serde(default = "even_loads")]
    dye_load_by_density: [[f64; DENSITY_NODES]; 3],
    /// How far each layer's tone curve runs ahead of the mean of the three, in stops.
    #[serde(default)]
    layer_shift_ev: [[f64; SHIFT_NODES]; 3],
    /// Density each layer gains per unit that it exceeds the blurred density of the other two.
    #[serde(default)]
    interlayer: f64,
    /// Density each layer gains per unit that it exceeds its own blurred density.
    #[serde(default)]
    intralayer: f64,
    /// The part of `interlayer` that acts at edges, which exaggerating the stock leaves alone.
    #[serde(skip)]
    coupled_edges: f64,
    layers: [[[f64; 3]; 2]; 3],
}

fn even_loads() -> [[f64; DENSITY_NODES]; 3] {
    [[1.0; DENSITY_NODES]; 3]
}

fn one() -> f64 {
    1.0
}

static PROFILES: LazyLock<Profiles> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../profiles/emulsions.json"))
        .expect("bundled emulsion profiles")
});

static FIRST_NEGATIVES: LazyLock<FirstNegatives> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../profiles/negatives-0.19.json"))
        .expect("bundled 0.19 negative profiles")
});

fn material(settings: &Settings, print: bool) -> Material {
    if print {
        return if settings.print_medium == 1 {
            PROFILES.paper
        } else {
            PROFILES.film
        };
    }
    let (generic, stocks) = if settings.legacy() {
        (FIRST_NEGATIVES.negative, &FIRST_NEGATIVES.negative_stocks)
    } else {
        (PROFILES.negative, &PROFILES.negative_stocks)
    };
    let index = settings.effective_negative_stock();
    if index == 0 {
        return generic;
    }
    // The first film model has fewer stocks.
    let Some(&stock) = stocks.get(index as usize - 1) else {
        return generic;
    };
    if settings.stock_strength == 1.0 {
        return Material {
            coupled_edges: stock.interlayer,
            ..stock
        };
    }

    // Strengths above 1 (up to 4) exaggerate the stock's
    // tone and colour. Grain clouds stay at the real stock: extrapolated cloud fractions and dye
    // loads would leave their valid ranges.
    let strength = settings.stock_strength;
    let blend_by = |strength: f64, base: f64, target: f64| base + (target - base) * strength;
    let blend = |base: f64, target: f64| blend_by(strength, base, target);
    let blend_triplet = |base: [f64; 3], target: [f64; 3]| {
        std::array::from_fn(|index| blend(base[index], target[index]).max(0.0))
    };
    let grain_strength = strength.min(1.0);
    let blend_table = |strength: f64, base: &[f64], target: &[f64], index: usize| {
        blend_by(strength, base[index], target[index])
    };
    Material {
        fog_grain: blend_by(grain_strength, generic.fog_grain, stock.fog_grain),
        dye_load_by_density: std::array::from_fn(|layer| {
            let [base, target] =
                [&generic, &stock].map(|material| &material.dye_load_by_density[layer]);
            std::array::from_fn(|index| blend_table(grain_strength, base, target, index))
        }),
        layer_shift_ev: std::array::from_fn(|layer| {
            let [base, target] = [&generic, &stock].map(|material| &material.layer_shift_ev[layer]);
            std::array::from_fn(|index| blend_table(grain_strength, base, target, index))
        }),
        // Couplers much stronger than real ones clip saturated colours.
        interlayer: blend_by(strength.min(2.0), generic.interlayer, stock.interlayer),
        coupled_edges: blend_by(grain_strength, generic.interlayer, stock.interlayer),
        intralayer: blend_by(grain_strength, generic.intralayer, stock.intralayer),
        fog_density: blend(generic.fog_density, stock.fog_density).max(0.0),
        image_density_range: blend(generic.image_density_range, stock.image_density_range).max(0.1),
        exposure_knee: blend(generic.exposure_knee, stock.exposure_knee).max(0.0),
        shoulder_range: blend(generic.shoulder_range, stock.shoulder_range).max(0.05),
        saturation: blend(generic.saturation, stock.saturation).max(0.0),
        exposure_balance_ev: std::array::from_fn(|index| {
            blend(
                generic.exposure_balance_ev[index],
                stock.exposure_balance_ev[index],
            )
        }),
        development_sensitivity: blend_triplet(
            generic.development_sensitivity,
            stock.development_sensitivity,
        ),
        layers: std::array::from_fn(|layer| {
            std::array::from_fn(|cloud| {
                std::array::from_fn(|index| {
                    blend_by(
                        grain_strength,
                        generic.layers[layer][cloud][index],
                        stock.layers[layer][cloud][index],
                    )
                })
            })
        }),
        ..generic
    }
}

fn active(settings: &Settings, print: bool) -> bool {
    if print {
        settings.print_grain > 1e-6
    } else {
        settings.grain > 1e-6
    }
}

fn sigma(edge: u32, settings: &Settings, print: bool, layer: usize, diameter: f64) -> f64 {
    let scale = 2.0 * f64::from(edge) / (1000.0 * settings.negative_width);
    if print {
        diameter * scale / settings.enlargement
    } else {
        diameter * scale * settings.grain.sqrt() * settings.grain_size * settings.layer_size[layer]
    }
}

fn cloud_radius(sigma: f64) -> usize {
    if sigma == 0.0 {
        0
    } else {
        (4.0 * sigma).ceil().max(1.0) as usize
    }
}

/// Reference photo area for Auto grain: the editor's viewport on a 1200 × 2608 px phone with
/// the bottom panel open. Fit shrinks photos to this size and never enlarges them.
const AUTO_VIEW: [f64; 2] = [1200.0, 1500.0];
/// Luma-weighted fine-cloud sigma, in screen pixels at Fit, that viewers picked as just clearly
/// visible across 0.3–200 MP photos: their 1.1 px mean over the layers of the earlier Generic
/// profile (2.2, 2.0, 2.35 µm) is 1.058 px luma-weighted.
const AUTO_SCREEN_SIGMA: f64 =
    1.1 * (0.2126 * 2.2 + 0.7152 * 2.0 + 0.0722 * 2.35) / ((2.2 + 2.0 + 2.35) / 3.0);
/// Visibility is mostly luminance, so the fine-cloud reference weights layers by Rec. 709 luma.
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

/// Grain size multiplier that makes the negative's fine clouds visible at Fit.
///
/// The result accounts for the stock's cloud sizes, the format width, the per-layer size
/// multipliers and the grain amount, and stays within the renderer's halo limit.
pub fn auto_grain_size([width, height]: [u32; 2], settings: &Settings) -> f64 {
    let [width, height] = [f64::from(width.max(1)), f64::from(height.max(1))];
    let fit = (AUTO_VIEW[0] / width).min(AUTO_VIEW[1] / height).min(1.0);
    let target = AUTO_SCREEN_SIGMA / fit;
    let unit = Settings {
        grain: settings.grain.max(1e-6),
        grain_size: 1.0,
        ..*settings
    };
    let edge = width.max(height) as u32;
    let layers = &material(&unit, false).layers;
    let fine = (0..3)
        .map(|layer| LUMA[layer] * sigma(edge, &unit, false, layer, layers[layer][0][0]))
        .sum::<f64>();
    let widest = (0..3)
        .flat_map(|layer| layers[layer].iter().map(move |cloud| (layer, cloud[0])))
        .map(|(layer, diameter)| sigma(edge, &unit, false, layer, diameter))
        .fold(0.0, f64::max);
    let limit = (MAX_HALO as f64 - 1.0) / (4.0 * widest);
    (target / fine).min(limit).max(0.1)
}

pub fn enlarger_sigma(edge: u32, settings: &Settings) -> f64 {
    settings.enlarger_blur * f64::from(edge)
        / (1000.0 * settings.negative_width * settings.enlargement)
}

pub fn padding(edge: u32, settings: &Settings) -> Result<u32, String> {
    let mut total = 0;
    for print in [false, true] {
        if (print && settings.print_medium == 0) || !active(settings, print) {
            continue;
        }
        let mut halo = 0;
        for (layer, clouds) in material(settings, print).layers.iter().enumerate() {
            for &[size, _, _] in clouds {
                halo = halo.max(cloud_radius(sigma(edge, settings, print, layer, size)));
            }
        }
        if halo > MAX_HALO {
            return Err("The source is too large for the selected grain and film format".into());
        }
        total += halo.div_ceil(2) as u32;
    }
    if settings.print_medium != 0 {
        total += (4.0 * enlarger_sigma(edge, settings)).ceil() as u32;
    }
    if let Some(coupling) = coupling(edge, settings) {
        total += (4.0 * coupling.sigma).ceil() as u32;
    }
    total += (4.0 * settings.scan_blur).ceil() as u32;
    total += ((settings.scan_aperture - 1.0) / 2.0).ceil() as u32;
    Ok(total)
}

pub fn scan_curve() -> [f32; 3] {
    let profile = &PROFILES.negative;
    [
        profile.image_density_range as f32,
        profile.exposure_knee as f32,
        (1.0 / profile.exposure_knee).asinh() as f32,
    ]
}

pub struct Emulsion {
    pub words: Vec<u32>,
    pub halo: u32,
    pub tones: u32,
    pub stochastic: bool,
    pub saturation: f32,
    pub base_light: f32,
    /// Table rows per square root of density, or 0 for tables indexed by 8-bit tone.
    pub row_scale: f32,
    /// RMS density of a pixel's grain in each layer, by row. Empty for a print.
    pub noise: Vec<[f32; 4]>,
}

impl Emulsion {
    pub fn new(edge: u32, settings: &Settings, print: bool, reference: bool) -> Self {
        if !print && !settings.legacy() {
            return Self::negative(edge, settings, reference);
        }
        let profile = material(settings, print);
        let active = active(settings, print);
        let stochastic = active && !reference;
        let tones = if print { 4096 } else { 256 };
        let load = if print {
            settings.print_grain
        } else {
            settings.grain_load * (settings.development / 3.0).exp2()
        };
        let rate_start = POPULATIONS * 3;
        let alias_start = rate_start + POPULATIONS * tones;
        let mut words = vec![
            0;
            alias_start
                + if stochastic {
                    POPULATIONS * tones * ALIAS_SIZE
                } else {
                    0
                }
        ];
        let mut halo = 0;
        for (layer, clouds) in profile.layers.iter().enumerate() {
            let exposure = if print {
                settings.print_exposure + settings.print_lights[layer]
            } else {
                settings.exposure + profile.exposure_balance_ev[layer]
            };
            let gain = exposure.exp2();
            let slope =
                (settings.development * profile.development_sensitivity[layer] / 2.0).exp2();
            let densities: Vec<_> = (0..tones)
                .map(|tone| {
                    let signal = tone as f64 / (tones - 1) as f64;
                    f64::from(target_density(&profile, signal, gain, slope, print) as f32)
                })
                .collect();
            for (population, &[size, peak, fraction]) in clouds.iter().enumerate() {
                let cloud = 2 * layer + population;
                let sigma = if active {
                    sigma(edge, settings, print, layer, size)
                } else {
                    0.0
                };
                let radius = cloud_radius(sigma);
                halo = halo.max(radius);
                let weights = gaussian(sigma, radius);
                let dye_load = if active {
                    peak * load * 2.0 * std::f64::consts::PI * sigma * sigma
                } else {
                    1.0
                };
                let fraction = if !active {
                    f64::from(population == 0)
                } else if !print && settings.coarse_fraction >= 0.0 {
                    if population == 1 {
                        settings.coarse_fraction
                    } else {
                        1.0 - settings.coarse_fraction
                    }
                } else {
                    fraction
                };
                let events = if !active {
                    fraction
                } else if reference {
                    fraction / dye_load
                } else {
                    let log_ten = std::f64::consts::LN_10;
                    let mut mass = 0.0;
                    for &x in &weights {
                        for &y in &weights {
                            mass -= (-log_ten * dye_load * x * y).exp_m1();
                        }
                    }
                    fraction * log_ten / mass
                };
                words[cloud * 3] = radius as u32;
                words[cloud * 3 + 1] = words.len() as u32;
                words[cloud * 3 + 2] = (dye_load as f32).to_bits();
                words.extend(weights.iter().map(|&weight| (weight as f32).to_bits()));
                for (tone, &density) in densities.iter().enumerate() {
                    let row = cloud * tones + tone;
                    let rate = (density * events) as f32;
                    words[rate_start + row] = rate.to_bits();
                }
            }
        }
        if stochastic {
            fill_alias_tables(&mut words[rate_start..], POPULATIONS * tones);
        }

        let fog = if print || settings.print_medium != 0 {
            profile.fog_density
        } else {
            0.0
        };
        Self {
            words,
            halo: halo as u32,
            tones: tones as u32,
            stochastic,
            saturation: profile.saturation as f32,
            base_light: 10_f32.powf(-(fog as f32)),
            row_scale: 0.0,
            noise: Vec::new(),
        }
    }

    /// The current film model's negative. Its tables are indexed by density, so exposure leaves
    /// them alone, and the mix and dye load of the clouds change with density.
    ///
    /// The words hold the same header, rates and alias tables as above, then the dye per event of
    /// each layer and row relative to the load in the header.
    fn negative(edge: u32, settings: &Settings, reference: bool) -> Self {
        let profile = material(settings, false);
        let active = active(settings, false);
        let stochastic = active && !reference;
        let limit = density_limit(&profile);
        let load = settings.grain_load * (settings.development / 3.0).exp2();
        let densities: [f64; ROWS] =
            std::array::from_fn(|row| limit * (row as f64 / (ROWS - 1) as f64).powi(2));
        let rate_start = POPULATIONS * 3;
        let scale_start = rate_start + POPULATIONS * ROWS * (1 + ALIAS_SIZE);
        let mut words = vec![
            0;
            if stochastic {
                scale_start + 3 * ROWS
            } else {
                rate_start + POPULATIONS * ROWS
            }
        ];
        let mut noise = vec![[0.0; 4]; ROWS];
        let mut halo = 0;
        for (layer, clouds) in profile.layers.iter().enumerate() {
            let scales = densities
                .map(|density| at_density(&profile.dye_load_by_density[layer], density).max(1e-3));
            let coarse = if settings.coarse_fraction >= 0.0 {
                settings.coarse_fraction
            } else {
                clouds[1][2]
            };
            let mut variance = [0.0; ROWS];
            for (population, &[size, peak, _]) in clouds.iter().enumerate() {
                let cloud = 2 * layer + population;
                let sigma = if active {
                    sigma(edge, settings, false, layer, size)
                } else {
                    0.0
                };
                let radius = cloud_radius(sigma);
                halo = halo.max(radius);
                let weights = gaussian(sigma, radius);
                let dye_load = if active {
                    peak * load * 2.0 * std::f64::consts::PI * sigma * sigma
                } else {
                    1.0
                };
                words[cloud * 3] = radius as u32;
                words[cloud * 3 + 1] = words.len() as u32;
                words[cloud * 3 + 2] = (dye_load as f32).to_bits();
                words.extend(weights.iter().map(|&weight| (weight as f32).to_bits()));

                let mass = CloudMass::new(&weights, dye_load, &scales);
                // Share of one cloud's dye that lands in a pixel, squared and summed over the
                // sites around it. A pixel averages two by two sites.
                let spread: f64 = (0..=weights.len())
                    .map(|index| {
                        let at = |index: usize| weights.get(index).copied().unwrap_or(0.0);
                        (0.5 * (at(index) + at(index.wrapping_sub(1)))).powi(2)
                    })
                    .sum();
                for (row, &density) in densities.iter().enumerate() {
                    let coarse = coarse_at_density(coarse, density);
                    let fraction = match (active, population) {
                        (false, _) => f64::from(population == 0),
                        (true, 0) => 1.0 - coarse,
                        (true, _) => coarse,
                    };
                    let amount = (density + profile.fog_grain) * fraction;
                    let rate = if active {
                        amount * std::f64::consts::LN_10 / mass.at(scales[row])
                    } else {
                        amount
                    };
                    if active {
                        variance[row] += rate * (dye_load * scales[row] * spread).powi(2);
                    }
                    let value = if stochastic || !active {
                        rate
                    } else {
                        amount / dye_load
                    };
                    words[rate_start + cloud * ROWS + row] = (value as f32).to_bits();
                }
            }
            for row in 0..ROWS {
                noise[row][layer] = variance[row].sqrt() as f32;
                if stochastic {
                    words[scale_start + layer * ROWS + row] = (scales[row] as f32).to_bits();
                }
            }
        }
        if stochastic {
            fill_alias_tables(&mut words[rate_start..], POPULATIONS * ROWS);
        }
        // A print sees the whole base. A scan subtracts it, apart from the random fog.
        let base = if settings.print_medium != 0 {
            (profile.fog_density - profile.fog_grain).max(0.0)
        } else {
            0.0
        };
        Self {
            words,
            halo: halo as u32,
            tones: ROWS as u32,
            stochastic,
            saturation: 1.0,
            base_light: 10_f32.powf(-(base as f32)),
            row_scale: ((ROWS - 1) as f64 / limit.sqrt()) as f32,
            noise,
        }
    }
}

/// These tables take milliseconds, and a slider that changes the clouds needs new ones for every
/// frame, so share them between threads. `words` holds the rates, then room for their tables.
fn fill_alias_tables(words: &mut [u32], rows: usize) {
    let (rates, aliases) = words.split_at_mut(rows);
    let aliases = &mut aliases[..rows * ALIAS_SIZE];
    let fill = |rates: &[u32], aliases: &mut [u32]| {
        for (rate, table) in rates.iter().zip(aliases.chunks_mut(ALIAS_SIZE)) {
            let rate = f32::from_bits(*rate);
            if rate > 0.0 && rate <= 64.0 {
                fill_aliases(f64::from(rate), table);
            }
        }
    };
    if cfg!(target_family = "wasm") {
        // A web page has no threads.
        fill(rates, aliases);
        return;
    }
    let chunk = rows.div_ceil(ALIAS_THREADS);
    std::thread::scope(|scope| {
        for (rates, aliases) in rates
            .chunks(chunk)
            .zip(aliases.chunks_mut(chunk * ALIAS_SIZE))
        {
            scope.spawn(move || fill(rates, aliases));
        }
    });
}

/// Light that one cloud removes, summed over its sites, as a function of its dye load.
struct CloudMass {
    logs: [f64; Self::NODES],
    /// Mass relative to the load, which changes slowly.
    ratios: [f64; Self::NODES],
}

impl CloudMass {
    const NODES: usize = 9;

    fn new(weights: &[f64], dye_load: f64, scales: &[f64]) -> Self {
        let low = scales.iter().copied().fold(f64::MAX, f64::min).ln();
        let high = scales.iter().copied().fold(f64::MIN, f64::max).ln();
        let half = weights.len() / 2;
        let logs: [f64; Self::NODES] =
            std::array::from_fn(|i| low + (high - low) * i as f64 / (Self::NODES - 1) as f64);
        let mut ratios = [0.0; Self::NODES];
        for (i, ratio) in ratios.iter_mut().enumerate() {
            *ratio = dye_load * mass_ratio(weights, half, dye_load * logs[i].exp());
        }
        Self { logs, ratios }
    }

    fn at(&self, scale: f64) -> f64 {
        scale * interpolate(&self.logs, &self.ratios, scale.ln())
    }
}

/// Light that a cloud with this load removes, per unit of load. Clouds are symmetric, so a quarter
/// of the sites is enough.
fn mass_ratio(weights: &[f64], half: usize, load: f64) -> f64 {
    let mut mass = 0.0;
    for (i, &x) in weights[half..].iter().enumerate() {
        for (j, &y) in weights[half..].iter().enumerate() {
            let copies = if i == 0 { 1.0 } else { 2.0 } * if j == 0 { 1.0 } else { 2.0 };
            mass -= copies * (-std::f64::consts::LN_10 * load * x * y).exp_m1();
        }
    }
    mass / load
}

fn interpolate(nodes: &[f64], values: &[f64], at: f64) -> f64 {
    let upper = nodes
        .partition_point(|&node| node < at)
        .clamp(1, nodes.len() - 1);
    let [low, high] = [nodes[upper - 1], nodes[upper]];
    let t = if high > low {
        ((at - low) / (high - low)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    values[upper - 1] + t * (values[upper] - values[upper - 1])
}

fn at_density(values: &[f64], density: f64) -> f64 {
    interpolate(&PROFILES.density_nodes, values, density)
}

/// The share of density in coarse clouds, given their share at middle grey.
fn coarse_at_density(coarse: f64, density: f64) -> f64 {
    if coarse <= 0.0 || coarse >= 1.0 {
        return coarse;
    }
    let odds = (coarse / (1.0 - coarse)).ln() + at_density(&PROFILES.coarse_shift, density);
    1.0 / (1.0 + (-odds).exp())
}

/// The highest density a layer can reach.
fn density_limit(profile: &Material) -> f64 {
    profile.image_density_range + profile.shoulder_range
}

/// Development inhibitor that a layer releases into itself and its neighbours.
pub struct Coupling {
    pub interlayer: f64,
    pub edges: f64,
    pub intralayer: f64,
    /// How far the inhibitor spreads, in pixels.
    pub sigma: f64,
}

/// How far development inhibitor spreads from the dye it was released with, in micrometres. An
/// estimate that puts the edge effect at the 10–20 cycles/mm where Kodak's MTF curves exceed 100%.
const INHIBITOR_SIGMA: f64 = 15.0;

pub fn coupling(edge: u32, settings: &Settings) -> Option<Coupling> {
    if settings.legacy() {
        return None;
    }
    let profile = material(settings, false);
    (profile.interlayer > 0.0 || profile.intralayer > 0.0).then(|| Coupling {
        interlayer: profile.interlayer,
        edges: profile.coupled_edges,
        intralayer: profile.intralayer,
        sigma: INHIBITOR_SIGMA * f64::from(edge) / (1000.0 * settings.negative_width),
    })
}

/// How a negative turns light into density, before and after the coupling between its layers.
pub struct Response {
    pub gain: f32,
    pub knee: f32,
    /// Density per unit of asinh(light / knee), before the shoulder.
    pub contrast: f32,
    /// Applied to the light in sRGB code values, net of the saturation that the couplers add.
    pub saturation: f32,
    /// The density at the last node of [Self::layers].
    pub span: f32,
    /// Density of each layer by coupled density: development, colour balance, the layer's own
    /// curve and the shoulder.
    pub layers: Vec<[f32; 4]>,
}

pub fn response(settings: &Settings) -> Response {
    let profile = material(settings, false);
    let knee = profile.exposure_knee;
    let contrast = profile.image_density_range / (1.0 / knee).asinh();
    // Scene light reaches 16× white in a photo with a gain map.
    let span = contrast * (16.0 * settings.exposure.exp2().max(1.0) / knee).asinh();
    let slopes = slopes(&profile, settings);
    let stops: [f64; SHIFT_NODES] = std::array::from_fn(|index| {
        let t = index as f64 / (SHIFT_NODES - 1) as f64;
        SHIFT_STOPS[0] + t * (SHIFT_STOPS[1] - SHIFT_STOPS[0])
    });
    let mut layers: Vec<[f32; 4]> = (0..RESPONSE_NODES)
        .map(|node| {
            let coupled = span * node as f64 / (RESPONSE_NODES - 1) as f64;
            let light = knee * (coupled / contrast).sinh();
            let scene = (light.max(1e-9) / GREY).log2();
            let mut densities = [0.0; 4];
            for layer in 0..3 {
                let shift = profile.exposure_balance_ev[layer]
                    + interpolate(&stops, &profile.layer_shift_ev[layer], scene);
                densities[layer] = develop(&profile, light * shift.exp2(), slopes[layer]) as f32;
            }
            densities
        })
        .collect();
    // An exaggerated stock may shift its toe faster than the exposure rises.
    for node in 1..layers.len() {
        for layer in 0..3 {
            layers[node][layer] = layers[node][layer].max(layers[node - 1][layer]);
        }
    }
    Response {
        gain: settings.exposure.exp2() as f32,
        knee: knee as f32,
        contrast: contrast as f32,
        // Each layer gains 1.5 × interlayer of its distance from the mean of the three.
        saturation: (profile.saturation / (1.0 + 1.5 * profile.interlayer)) as f32,
        span: span as f32,
        layers,
    }
}

/// Contrast in stops for some development, as its slope at the start and how it levels off.
///
/// Colour film: the curves of Kodak Portra 800 (E-4040) at EI 800, 1600 and 3200 are 1.20 and 1.32
/// times as steep. Black-and-white film: those of Tri-X 400 in D-76 (F-4017) are 1.27 times as steep
/// after Kodak's time for a two-stop push, and 1.14 times after half of the extra time. Other films
/// borrow these, and pulling mirrors them. In Tri-X, that is close to Kodak's curve for 6 minutes.
const COLOUR_PUSH: [f64; 2] = [0.3365, 0.0675];
const SILVER_PUSH: [f64; 2] = [0.2085, 0.0195];
/// How much of the difference between the layers' `development_sensitivity` shows in Portra 800.
const PUSH_SPREAD: f64 = 0.35;

/// How much development steepens the tone curve of each layer.
fn slopes(profile: &Material, settings: &Settings) -> [f64; 3] {
    let development = settings.development;
    let sensitivity = profile.development_sensitivity;
    if !settings.measured() {
        return sensitivity.map(|sensitivity| (development * sensitivity / 2.0).exp2());
    }
    let [start, bend] = if settings.spectrum().is_some() {
        SILVER_PUSH
    } else {
        COLOUR_PUSH
    };
    let stops = start * development - bend * development * development.abs();
    let mean = sensitivity.iter().sum::<f64>() / 3.0;
    sensitivity.map(|own| (stops * (1.0 + PUSH_SPREAD * (own - mean))).exp2())
}

/// Random fog that the scan subtracts from each layer.
pub fn fog(settings: &Settings) -> f32 {
    if settings.legacy() {
        0.0
    } else {
        material(settings, false).fog_grain as f32
    }
}

/// How far the scan's black point sits above the fog, by density row, so that grain which would
/// scan darker than black does not lift the shadows.
///
/// Grain in black is a random density around the fog, and a scan cannot go below black. Clipping
/// alone would lift black by 0.4 of the RMS, by a different amount in each layer. This offset holds
/// the mean at the grain-free tone, up to one 8-bit level in pure black, and equally in all layers.
pub fn black_offsets(settings: &Settings, noise: &[[f32; 4]], row_scale: f32) -> Vec<[f32; 4]> {
    /// Density of the first sRGB level above black.
    const LIFT: f64 = 0.0009;
    let _span = crate::trace::span("black offsets");
    let colour = settings.grain_colour;
    let strength = settings.grain_strength * (-settings.grain_tone).exp2();
    noise
        .iter()
        .enumerate()
        .map(|(row, rms)| {
            let density = (row as f64 / f64::from(row_scale)).powi(2);
            let variance: [f64; 3] = std::array::from_fn(|layer| f64::from(rms[layer]).powi(2));
            let mut offsets = [0.0; 4];
            for layer in 0..3 {
                // Matches the grain balance in optics.wgsl.
                let mixed: f64 = (0..3)
                    .map(|other| {
                        let own = if other == layer { colour } else { 0.0 };
                        (own + (1.0 - colour) * LUMA[other]).powi(2) * variance[other]
                    })
                    .sum();
                let sigma = strength * mixed.sqrt();
                let target = density.hypot(LIFT);
                if sigma > 1e-7 && target < 4.0 * sigma {
                    offsets[layer] =
                        (density - sigma * clipped_normal_mean_inverse(target / sigma)) as f32;
                }
            }
            offsets
        })
        .collect()
}

/// The mean of a normal distribution with unit variance whose positive part averages `target`.
fn clipped_normal_mean_inverse(target: f64) -> f64 {
    let positive_part = |mean: f64| {
        let tail = 0.5 * libm::erfc(-mean / std::f64::consts::SQRT_2);
        let peak = (-0.5 * mean * mean).exp() / (2.0 * std::f64::consts::PI).sqrt();
        mean * tail + peak
    };
    let (mut low, mut high) = (-6.0, target);
    for _ in 0..32 {
        let middle = 0.5 * (low + high);
        if positive_part(middle) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

/// How much less contrast grain has in pixels twice as wide, as a factor that restores it.
///
/// A pixel averages the clouds it covers. Grain variance falls with the pixel's area plus the
/// 4πσ² correlation area of a Gaussian cloud, so clouds much larger than a pixel lose nothing.
pub fn half_size_contrast(edge: u32, settings: &Settings) -> f32 {
    let layers = &material(settings, false).layers;
    let sigma: f64 = (0..3)
        .map(|layer| LUMA[layer] * sigma(edge, settings, false, layer, layers[layer][0][0]))
        .sum();
    // Sites are half a pixel apart.
    let cloud = std::f64::consts::PI * sigma * sigma;
    ((4.0 + cloud) / (1.0 + cloud)).sqrt() as f32
}

/// Mean density of each layer by 8-bit tone, and the saturation applied before exposure, for a
/// negative that is scanned directly.
pub fn negative_response(settings: &Settings) -> (Vec<[f32; 4]>, f32) {
    let profile = material(settings, false);
    let layers: [(f64, f64); 3] = std::array::from_fn(|layer| {
        let exposure = settings.exposure + profile.exposure_balance_ev[layer];
        let sensitivity = profile.development_sensitivity[layer];
        (
            exposure.exp2(),
            (settings.development * sensitivity / 2.0).exp2(),
        )
    });
    let densities = (0..256)
        .map(|tone| {
            let signal = f64::from(tone) / 255.0;
            let [r, g, b] = layers
                .map(|(gain, slope)| target_density(&profile, signal, gain, slope, false) as f32);
            [r, g, b, 0.0]
        })
        .collect();
    (densities, profile.saturation as f32)
}

fn target_density(profile: &Material, signal: f64, gain: f64, slope: f64, print: bool) -> f64 {
    if print {
        let response = (signal * gain / profile.exposure_midpoint).powf(profile.contrast);
        return profile.image_density_range * response / (1.0 + response);
    }
    let linear = if signal <= 0.04045 {
        signal / 12.92
    } else {
        ((signal + 0.055) / 1.055).powf(2.4)
    };
    develop(profile, linear * gain, slope)
}

/// Density of one layer for its exposure in linear light.
fn develop(profile: &Material, exposure: f64, slope: f64) -> f64 {
    let range = profile.image_density_range;
    let knee = profile.exposure_knee;
    let density = range * (exposure / knee).asinh() * slope / (1.0 / knee).asinh();
    if density > range {
        range - profile.shoulder_range * (-(density - range) / profile.shoulder_range).exp_m1()
    } else {
        density
    }
}

pub fn optics(sigma: f64, aperture: f64) -> Vec<f32> {
    let radius = (4.0 * sigma).ceil() as usize;
    let box_radius = ((aperture - 1.0) / 2.0).ceil() as usize;
    let gaussian = gaussian(sigma, radius);
    let mut result = vec![0.0; 2 * (radius + box_radius) + 1];
    for j in 0..=2 * box_radius {
        let weight =
            (aperture / 2.0 + 0.5 - j.abs_diff(box_radius) as f64).clamp(0.0, 1.0) / aperture;
        for (i, g) in gaussian.iter().enumerate() {
            result[i + j] += (g * weight) as f32;
        }
    }
    result
}

fn gaussian(sigma: f64, radius: usize) -> Vec<f64> {
    if radius == 0 {
        return vec![1.0];
    }
    let scale = 1.0 / (std::f64::consts::SQRT_2 * sigma);
    let radius = radius as i32;
    let mut lower = 0.5 * libm::erfc((f64::from(radius) + 0.5) * scale);
    let mut weights = Vec::with_capacity((2 * radius + 1) as usize);
    for i in -radius..=radius {
        let upper = 0.5 * libm::erfc((-f64::from(i) - 0.5) * scale);
        weights.push(upper - lower);
        lower = upper;
    }
    let total: f64 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= total;
    }
    weights
}

fn fill_aliases(rate: f64, aliases: &mut [u32]) {
    let mut mass = [0.0; ALIAS_SIZE];
    mass[0] = (-rate).exp();
    for i in 1..ALIAS_SIZE {
        mass[i] = mass[i - 1] * rate / i as f64;
    }
    let scale = ALIAS_SIZE as f64 / mass.iter().sum::<f64>();
    let (mut small, mut large) = ([0; ALIAS_SIZE], [0; ALIAS_SIZE]);
    let (mut slen, mut llen) = (0, 0);
    for (i, mass) in mass.iter_mut().enumerate() {
        aliases[i] = i as u32;
        *mass *= scale;
        if *mass < 1.0 {
            small[slen] = i;
            slen += 1;
        } else {
            large[llen] = i;
            llen += 1;
        }
    }
    while slen > 0 && llen > 0 {
        slen -= 1;
        llen -= 1;
        let slot = small[slen];
        let alias = large[llen];
        let cutoff = (mass[slot] * f64::from(1_u32 << 25)) as u32;
        aliases[slot] = (cutoff << 7) | alias as u32;
        mass[alias] -= 1.0 - mass[slot];
        if mass[alias] < 1.0 {
            small[slen] = alias;
            slen += 1;
        } else {
            large[llen] = alias;
            llen += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit_sigma(width: u32, height: u32, settings: &Settings) -> f64 {
        let size = auto_grain_size([width, height], settings);
        let sized = Settings {
            grain_size: size,
            ..*settings
        };
        let edge = width.max(height);
        let layers = &material(&sized, false).layers;
        let fine = (0..3)
            .map(|l| LUMA[l] * sigma(edge, &sized, false, l, layers[l][0][0]))
            .sum::<f64>();
        let fit = (1200.0 / f64::from(width))
            .min(1500.0 / f64::from(height))
            .min(1.0);
        fine * fit
    }

    #[test]
    fn auto_grain_is_visible_at_fit_for_every_resolution() {
        let settings = Settings::default();
        for [width, height] in [
            [671, 447],
            [1225, 817],
            [4243, 2829],
            [17321, 11547],
            [3000, 4000],
        ] {
            let seen = fit_sigma(width, height, &settings);
            assert!(
                (seen - AUTO_SCREEN_SIGMA).abs() < 1e-9,
                "{width}×{height}: {seen}"
            );
        }
    }

    #[test]
    fn auto_grain_matches_the_calibration_picks() {
        let settings = Settings::default();
        // Generic stock on 35 mm: about 7.5× above the viewport width, larger on small photos.
        let large = auto_grain_size([8660, 5773], &settings);
        assert!((7.0..8.0).contains(&large), "{large}");
        assert!((auto_grain_size([17321, 11547], &settings) - large).abs() < 1e-9);
        let small = auto_grain_size([671, 447], &settings);
        assert!((13.0..14.0).contains(&small), "{small}");
    }

    #[test]
    fn auto_grain_follows_amount_stock_and_format() {
        let base = Settings::default();
        let size = auto_grain_size([4000, 3000], &base);
        let doubled = auto_grain_size([4000, 3000], &Settings { grain: 4.0, ..base });
        assert!((doubled - size / 2.0).abs() < 1e-9);
        let medium = auto_grain_size(
            [4000, 3000],
            &Settings {
                negative_width: 56.0,
                ..base
            },
        );
        assert!((medium - size * 56.0 / 36.0).abs() < 1e-9);
        let ektar = Settings {
            negative_stock: 3,
            ..base
        };
        assert!(auto_grain_size([4000, 3000], &ektar) > size);
        assert!((fit_sigma(4000, 3000, &ektar) - AUTO_SCREEN_SIGMA).abs() < 1e-9);
    }

    #[test]
    fn pushed_film_is_as_steep_as_measured() {
        // Red, green and blue of Portra 800 over middle grey, and Tri-X at two stops.
        for (stock, development, measured) in [
            (6, 1.0, [1.225, 1.184, 1.205]),
            (6, 2.0, [1.339, 1.321, 1.308]),
            (9, 2.0, [1.265; 3]),
            (9, -1.0, [0.833; 3]),
        ] {
            let settings = Settings {
                negative_stock: stock,
                development,
                film_model: crate::settings::FILM_MODEL,
                ..Settings::default()
            };
            let ours = slopes(&material(&settings, false), &settings);
            for (ours, measured) in ours.into_iter().zip(measured) {
                assert!(
                    (ours - measured).abs() < 0.05,
                    "{stock} {development}: {ours}"
                );
            }
        }
    }

    #[test]
    fn auto_grain_stays_within_the_halo_limit() {
        let settings = Settings {
            negative_width: 245.0,
            ..Settings::default()
        };
        let size = auto_grain_size([17321, 11547], &settings);
        let sized = Settings {
            grain_size: size,
            ..settings
        };
        assert!(padding(17321, &sized).is_ok());
    }

    #[test]
    fn grain_peaks_in_the_toe_and_neutrals_keep_their_tone() {
        let stocks = crate::settings::negative_stocks().iter();
        // The black-and-white films are newer than film model 1, and their grain is not like dye.
        let colour = stocks.filter(|stock| stock.spectrum.is_none()).count();
        for stock in 0..=colour as u32 {
            let settings = Settings {
                negative_stock: stock,
                film_model: 2,
                ..Settings::default()
            };
            // A 48 µm pixel, so the RMS compares with published granularity.
            let plate = Emulsion::new(750, &settings, false, true);
            let rms = |density: f32, layer: usize| {
                let row = (density.sqrt() * plate.row_scale).round() as usize;
                plate.noise[row][layer]
            };
            for layer in 0..3 {
                assert!(rms(0.3, layer) > 1.5 * rms(0.02, layer), "{stock} {layer}");
                // Kodak's curve for the green layer of Vision3 500T is nearly level here.
                assert!(1.1 * rms(0.3, layer) > rms(1.5, layer), "{stock} {layer}");
            }

            let mut old = settings;
            old.film_model = 1;
            let (before, _) = negative_response(&old);
            let response = response(&settings);
            for tone in (0..256).step_by(15) {
                let signal = tone as f32 / 255.0;
                let linear = if signal <= 0.04045 {
                    signal / 12.92
                } else {
                    ((signal + 0.055) / 1.055).powf(2.4)
                };
                let coupled = response.contrast * (linear * response.gain / response.knee).asinh();
                let node = coupled / response.span * (RESPONSE_NODES - 1) as f32;
                let mean = |row: [f32; 4]| (row[0] + row[1] + row[2]) / 3.0;
                let after = mean(response.layers[node.round() as usize]);
                assert!(
                    (after - mean(before[tone])).abs() < 0.03,
                    "{stock} {tone}: {after} {}",
                    mean(before[tone])
                );
            }
        }
    }
}
