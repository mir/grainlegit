//! What `scripts/perf` can measure. To add a scenario, add it to [ALL].

use crate::photos::{LARGE, SMALL};
use crate::stage::Stage;
use grainlegit_app::edit::{Edit, Tool};
use grainlegit_app::engine::Grain;
use grainlegit_app::looks::LOOKS;
use grainlegit_app::scene::Explained;
use grainlegit_renderer::{CloseUp, Mount, PAPERS, Subject};
use std::time::Duration;

type Outcome = Result<(), String>;

pub struct Scenario {
    pub name: &'static str,
    pub about: &'static str,
    /// Whether `perf check` has it if nobody names one.
    pub usual: bool,
    /// Runs once, untimed, with [Stage::reset] done.
    pub prepare: fn(&mut Stage) -> Outcome,
    /// The work to time. The same step has to do the same work each time, and the next one
    /// different work, because the engine keeps what did not change.
    pub step: fn(&mut Stage, u32) -> Outcome,
    /// Whether steps are live frames, of which the CPU prepares one while the GPU draws another.
    pub live: bool,
    /// Time from one step to the next, if a display sets the pace.
    pub pace: Option<Duration>,
}

const USUAL: Scenario = Scenario {
    name: "",
    about: "",
    usual: true,
    prepare: |stage| stage.open(SMALL),
    step: |_, _| Ok(()),
    live: false,
    pace: None,
};

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "open",
        about: "show another photo",
        step: |stage, _| {
            stage.open(SMALL)?;
            stage.frame(Grain::Exact)
        },
        ..USUAL
    },
    Scenario {
        name: "slider",
        live: true,
        about: "a live frame while exposure moves",
        step: |stage, step| {
            stage.scene.edit.film.negative.exposure = spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "slider-chart",
        live: true,
        about: "the same with the chart that the app shows above the finger",
        step: |stage, step| {
            let before = stage.plain.edit;
            stage.scene.edit.film.negative.exposure = spread(step);
            let chart = |edit| CloseUp {
                edit,
                subject: Subject::Greys,
            };
            stage.scene.close_up = Some(Explained {
                now: chart(stage.scene.edit),
                before: Some(chart(before)),
            });
            stage.show_close_up();
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "slider-120hz",
        live: true,
        about: "the slider at the pace of a 120 Hz display, where the GPU may slow its clock",
        usual: false,
        step: |stage, step| {
            stage.scene.edit.film.negative.exposure = spread(step);
            stage.frame(Grain::Live)
        },
        pace: Some(Duration::from_micros(8333)),
        ..USUAL
    },
    Scenario {
        name: "paper-slider",
        live: true,
        about: "a live frame while paper strength moves",
        step: |stage, step| {
            stage.scene.edit.film.print.paper_strength = 0.5 + spread(step) / 2.0;
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "grain-slider",
        live: true,
        about: "a live frame while grain size moves",
        step: |stage, step| {
            stage.scene.edit.film.clouds.grain_size = 1.0 + spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "border-slider",
        live: true,
        about: "a live frame on linen while its border grows",
        step: |stage, step| {
            mount(stage, "linen", 0);
            stage.scene.edit.mount.border = 2.0 + 18.0 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "wool-border-slider",
        live: true,
        about: "a live frame on wool while its border grows, with loose hairs at the edge",
        step: |stage, step| {
            mount(stage, "wool", 0);
            stage.scene.edit.mount.border = 2.0 + 18.0 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "look-slider",
        live: true,
        about: "a live frame while the strength of a worn look on fibre paper moves",
        step: |stage, step| strengthen(stage, "Storm", step),
        ..USUAL
    },
    Scenario {
        name: "look-slider-cotton",
        live: true,
        about: "the same for a worn look on cotton",
        step: |stage, step| strengthen(stage, "Gritty", step),
        ..USUAL
    },
    Scenario {
        name: "table-slider",
        live: true,
        about: "a live frame on glossy paper while the colour of the table changes",
        step: |stage, step| {
            mount(stage, "gloss", 0);
            stage.scene.edit.mount.table.colour = spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "dust-slider",
        live: true,
        about: "a live frame on glossy paper while its dust grows",
        step: |stage, step| {
            mount(stage, "gloss", 0);
            stage.scene.edit.mount.dust = 5.0 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "glass-slider",
        live: true,
        about: "a live frame on glossy paper while it sticks to glass for longer",
        step: |stage, step| {
            mount(stage, "gloss", 0);
            stage.scene.edit.mount.aging = 1;
            stage.scene.edit.mount.age = 0.1 + 0.9 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "album-slider",
        live: true,
        about: "a live frame on glossy paper while it gets old in an album",
        step: |stage, step| {
            mount(stage, "gloss", 0);
            stage.scene.edit.mount.aging = 2;
            stage.scene.edit.mount.age = 0.1 + 0.9 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "sun-slider",
        live: true,
        about: "a live frame on linen while one side fades, stains and frays",
        step: |stage, step| {
            mount(stage, "linen", 0);
            stage.scene.edit.mount.aging = 3;
            stage.scene.edit.mount.age = 0.1 + 0.9 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "wrinkle-slider",
        live: true,
        about: "a live frame on linen while its wrinkles rise",
        step: |stage, step| {
            mount(stage, "linen", 0);
            stage.scene.edit.film.print.making.wrinkles = 0.1 + 2.9 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "fold-slider",
        live: true,
        about: "a live frame on linen folded twice, while its wear moves",
        step: |stage, step| {
            mount(stage, "linen", 2);
            stage.scene.edit.mount.wear = spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "folded-slider",
        live: true,
        about: "a live frame on folded fibre paper while exposure moves",
        step: |stage, step| {
            mount(stage, "fibre", 2);
            stage.scene.edit.film.negative.exposure = spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "fold-width-slider",
        live: true,
        about: "a live frame on fibre paper folded twice, while its folds get wider and move the print",
        step: |stage, step| {
            mount(stage, "fibre", 2);
            stage.scene.edit.mount.thickness = 0.3 + 2.0 * spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "wrinkled-slider",
        live: true,
        about: "a live frame on wrinkled linen while exposure moves",
        step: |stage, step| {
            mount(stage, "linen", 0);
            stage.scene.edit.film.negative.exposure = spread(step);
            stage.frame(Grain::Live)
        },
        ..USUAL
    },
    Scenario {
        name: "exact",
        about: "the exact frame after a slider stops",
        step: |stage, step| {
            stage.scene.edit.film.negative.exposure = spread(step) / 2.0;
            stage.frame(Grain::Exact)
        },
        ..USUAL
    },
    Scenario {
        name: "tile",
        about: "a tile of a 50 MP photo that is being saved",
        prepare: |stage| {
            stage.open(LARGE)?;
            stage.start_export()
        },
        step: |stage, step| stage.tile(step),
        ..USUAL
    },
    Scenario {
        name: "wrinkled-tile",
        about: "the same on crumpled linen, which needs more of the photo around a tile",
        prepare: |stage| {
            stage.open(LARGE)?;
            mount(stage, "linen", 0);
            stage.scene.edit.film.print.making.wrinkles = 3.0;
            stage.start_export()
        },
        step: |stage, step| stage.tile(step),
        ..USUAL
    },
    Scenario {
        name: "save",
        about: "save a 7 MP photo, with everything that runs beside the GPU",
        step: |stage, _| stage.save(),
        ..USUAL
    },
    Scenario {
        name: "save-large",
        about: "save a 50 MP photo",
        usual: false,
        prepare: |stage| stage.open(LARGE),
        step: |stage, _| stage.save(),
        ..USUAL
    },
];

/// Moves the slider of a look, which also changes its border and what happened to its sheet.
fn strengthen(stage: &mut Stage, look: &str, step: u32) -> Outcome {
    let place = LOOKS.iter().position(|other| other.name == look);
    let edit = Edit::plain().with_look(place.ok_or("There is no such look")?);
    // There and back again, each in 120 frames.
    let way = step % 240;
    let strength = 1.5 * way.min(240 - way) as f32 / 120.0;
    stage.scene.edit = edit.with(Tool::LookStrength, strength).native();
    stage.frame(Grain::Live)
}

/// Puts the picture on a sheet with a border and folds.
fn mount(stage: &mut Stage, paper: &str, folds: u32) {
    let place = PAPERS.iter().position(|other| other.id == paper);
    let edit = &mut stage.scene.edit;
    edit.film.print.paper = place.map_or(0, |place| place as u32 + 1);
    edit.mount = Mount {
        border: 12.0,
        exposed: true,
        folds,
        wear: 0.7,
        lit: true,
        ..Mount::default()
    };
}

/// Positions of a slider that cover it evenly after any number of steps.
fn spread(step: u32) -> f64 {
    const GOLDEN: f64 = 0.618_033_988_749_895;
    (f64::from(step + 1) * GOLDEN).fract()
}
