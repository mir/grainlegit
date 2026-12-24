//! The clock of the display. A scene for each of its frames, and no more, keeps finished frames
//! from queueing up behind each other, where they would age before anyone sees them.

use android_activity::ndk_sys::{
    AChoreographer, AChoreographer_getInstance, AChoreographer_postVsyncCallback,
    AChoreographerFrameCallbackData, AChoreographerFrameCallbackData_getFrameTimeNanos,
};
use std::cell::Cell;
use std::ffi::{c_int, c_void};

#[repr(C)]
struct Timespec {
    seconds: i64,
    nanos: i64,
}

unsafe extern "C" {
    fn clock_gettime(clock: c_int, time: *mut Timespec) -> c_int;
}

/// The time of the clock that touches and frames have.
pub fn now() -> f64 {
    const MONOTONIC: c_int = 1;
    let mut time = Timespec {
        seconds: 0,
        nanos: 0,
    };
    unsafe { clock_gettime(MONOTONIC, &mut time) };
    time.seconds as f64 + seconds(time.nanos)
}

pub fn seconds(nanos: i64) -> f64 {
    nanos as f64 / 1e9
}

#[derive(Default)]
struct Beat {
    asked: Cell<bool>,
    /// When the frame began that nobody took yet.
    began: Cell<Option<f64>>,
}

pub struct Frames {
    choreographer: *mut AChoreographer,
    /// Never freed, as Android may still call back.
    beat: &'static Beat,
    /// A frame that waits for its touches, by when it began.
    late: Option<f64>,
    /// Whether a finger moved since the last frame, and whether it did before that one.
    moved: bool,
    followed: bool,
}

unsafe extern "C" fn begin(data: *const AChoreographerFrameCallbackData, beat: *mut c_void) {
    // SAFETY: request passes a Beat, and Android calls on the same thread.
    let beat = unsafe { &*beat.cast::<Beat>() };
    let time = unsafe { AChoreographerFrameCallbackData_getFrameTimeNanos(data) };
    beat.asked.set(false);
    beat.began.set(Some(seconds(time)));
}

impl Frames {
    /// The clock for this thread, which has to poll its events.
    pub fn new() -> Self {
        Self {
            choreographer: unsafe { AChoreographer_getInstance() },
            beat: Box::leak(Box::default()),
            late: None,
            moved: false,
            followed: false,
        }
    }

    /// Wakes this thread when the next frame begins.
    pub fn request(&self) {
        if !self.beat.asked.replace(true) {
            let beat = std::ptr::from_ref(self.beat).cast_mut().cast();
            unsafe { AChoreographer_postVsyncCallback(self.choreographer, Some(begin), beat) };
        }
    }

    /// When the frame began that is due now, if one is. Touches have times of the same clock.
    ///
    /// `moved` tells whether a finger just did. Android sends its moves once for each frame too, but
    /// some come a moment after the frame began. A frame without them would show nothing new, and
    /// the next one would jump, so the frame waits for them. If the finger rests, only one does.
    pub fn take(&mut self, moved: bool) -> Option<f64> {
        self.moved |= moved;
        if let Some(began) = self.beat.began.take() {
            self.late = Some(began);
            if self.followed && !self.moved {
                self.followed = false;
                return None;
            }
        } else if !self.moved {
            return None;
        }
        let began = self.late.take()?;
        self.followed = std::mem::take(&mut self.moved);
        Some(began)
    }
}
