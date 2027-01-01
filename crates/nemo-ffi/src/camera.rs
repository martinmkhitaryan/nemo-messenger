//! The camera of a computer. A phone has its own way, and gives its pictures to `push_camera`.
#![cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use nemo_core::video::{CameraFrame, Yuv};
use nemo_core::Call;

use crate::{lock_err, FfiError, VideoPicture};

/// Who gets the pictures, from any thread.
pub(crate) trait Viewer: Sync {
    /// Asked many times a second. The camera is turned off after the first no.
    fn looks(&self) -> bool;
    fn see(&self, frame: &CameraFrame<'_>);
    /// Fine pictures, even if there are fewer of them.
    fn is_exact(&self) -> bool;
}

impl Viewer for Call {
    fn looks(&self) -> bool {
        self.films()
    }

    fn see(&self, frame: &CameraFrame<'_>) {
        self.push_camera(frame);
    }

    fn is_exact(&self) -> bool {
        false
    }
}

/// Looks through the camera of this computer for a QR code. No call is needed for it.
#[derive(uniffi::Object, Default)]
pub struct CodeCamera {
    state: Mutex<Looking>,
    changed: Condvar,
}

#[derive(Default)]
struct Looking {
    stopped: bool,
    number: u64,
    seen: Option<Seen>,
}

struct Seen {
    picture: Yuv,
    light: Vec<u8>,
    width: u32,
    height: u32,
}

/// A picture to draw, and its brightness in all detail, one byte for every pixel. That is where
/// the code is looked for.
#[derive(uniffi::Record, Clone)]
pub struct CodePicture {
    pub picture: VideoPicture,
    pub light: Vec<u8>,
    pub light_width: u32,
    pub light_height: u32,
}

impl Viewer for CodeCamera {
    fn looks(&self) -> bool {
        self.state.lock().is_ok_and(|state| !state.stopped)
    }

    fn see(&self, frame: &CameraFrame<'_>) {
        let Some(picture) = frame.upright() else { return };
        // The sizes fit, or there would be no picture.
        let (width, height) = (frame.width as usize, frame.height as usize & !1);
        let rows = frame.y.chunks(frame.y_stride.max(1)).take(height);
        let light = rows.flat_map(|row| &row[..width & !1]).copied().collect();
        if let Ok(mut state) = self.state.lock() {
            let (width, height) = (width as u32 & !1, height as u32);
            state.number += 1;
            state.seen = Some(Seen { picture, light, width, height });
            self.changed.notify_all();
        }
    }

    fn is_exact(&self) -> bool {
        true
    }
}

#[uniffi::export]
impl CodeCamera {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Films until `stop`, and waits as long. The error says why there are no pictures.
    pub fn film(&self) -> Result<(), FfiError> {
        /// The one before may need a moment to let go of the camera.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().map_err(|_| lock_err())?;
        film(self).map_err(Into::into)
    }

    pub fn stop(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.stopped = true;
            self.changed.notify_all();
        }
    }

    /// Waits for a picture that is newer than `after`, at most `timeout_ms`. The thread waits
    /// too, so not for the one that draws.
    pub fn wait_picture(
        &self,
        after: u64,
        timeout_ms: u32,
    ) -> Result<Option<CodePicture>, FfiError> {
        let state = self.state.lock().map_err(|_| lock_err())?;
        let wait = Duration::from_millis(timeout_ms.into());
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| !state.stopped && state.number == after)
            .map_err(|_| lock_err())?;
        if state.stopped || state.number == after {
            return Ok(None);
        }
        let (number, seen) = (state.number, state.seen.take());
        drop(state);
        Ok(seen.map(|seen| CodePicture {
            picture: VideoPicture {
                number,
                width: seen.picture.width,
                height: seen.picture.height,
                rgba: seen.picture.to_rgba(),
            },
            light: seen.light,
            light_width: seen.width,
            light_height: seen.height,
        }))
    }
}

/// Why there are no pictures.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoCamera {
    Missing,
    NotAllowed,
    Failed,
}

impl From<NoCamera> for FfiError {
    fn from(why: NoCamera) -> Self {
        FfiError::Core(
            match why {
                NoCamera::Missing => "No camera was found.",
                NoCamera::NotAllowed => {
                    "Nemo may not use the camera. Allow it in the system settings."
                }
                NoCamera::Failed => "The camera does not work. Another app may be using it.",
            }
            .into(),
        )
    }
}

/// Films until nobody looks any more. Waits as long.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn film<V: Viewer>(viewer: &V) -> Result<(), NoCamera> {
    use std::ffi::{c_int, c_void};
    use std::slice::from_raw_parts;

    /// What the camera needs to know. The same as `struct Viewer` in the C files.
    #[repr(C)]
    struct Hooks {
        viewer: *const c_void,
        exact: bool,
        looks: extern "C" fn(*const c_void) -> bool,
        frame: extern "C" fn(
            *const c_void,
            u32,
            u32,
            *const u8,
            *const u8,
            *const u8,
            usize,
            usize,
            usize,
        ),
        packed: extern "C" fn(*const c_void, *const u8, usize) -> bool,
    }

    extern "C" {
        /// Calls `looks` many times a second, and for every picture `frame`, or `packed` if it
        /// is a JPEG, from any thread. None is called after it has returned.
        fn nemo_camera_run(hooks: *const Hooks) -> c_int;
    }

    extern "C" fn looks<V: Viewer>(viewer: *const c_void) -> bool {
        // SAFETY: `film` has the viewer until `nemo_camera_run` returns.
        unsafe { &*viewer.cast::<V>() }.looks()
    }

    extern "C" fn frame<V: Viewer>(
        viewer: *const c_void,
        width: u32,
        height: u32,
        y: *const u8,
        u: *const u8,
        v: *const u8,
        y_stride: usize,
        uv_stride: usize,
        uv_step: usize,
    ) {
        // SAFETY: as above. The planes are as large as the strides say, until this returns; the
        // last row of a colour that shares its plane ends one step early.
        let (viewer, y, u, v) = unsafe {
            let rows = height as usize;
            let colours = (uv_stride * (rows / 2)).saturating_sub(uv_step - 1);
            (
                &*viewer.cast::<V>(),
                from_raw_parts(y, y_stride * rows),
                from_raw_parts(u, colours),
                from_raw_parts(v, colours),
            )
        };
        viewer.see(&CameraFrame {
            width,
            height,
            y,
            u,
            v,
            y_stride,
            uv_stride,
            uv_step,
            turn: 0,
        });
    }

    /// False if it cannot be read.
    extern "C" fn packed<V: Viewer>(viewer: *const c_void, data: *const u8, size: usize) -> bool {
        // SAFETY: as above, and there are `size` bytes until this returns.
        let (viewer, data) = unsafe { (&*viewer.cast::<V>(), from_raw_parts(data, size)) };
        let picture = crate::jpeg::Jpeg::read(data);
        if let Some(picture) = &picture {
            picture.with_frame(|frame| viewer.see(frame));
        }
        picture.is_some()
    }

    let hooks = Hooks {
        viewer: std::ptr::from_ref(viewer).cast(),
        exact: viewer.is_exact(),
        looks: looks::<V>,
        frame: frame::<V>,
        packed: packed::<V>,
    };
    // SAFETY: everything is as declared, and `viewer` outlives this.
    match unsafe { nemo_camera_run(&hooks) } {
        0 => Ok(()),
        1 => Err(NoCamera::Missing),
        2 => Err(NoCamera::NotAllowed),
        _ => Err(NoCamera::Failed),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn film<V: Viewer>(_: &V) -> Result<(), NoCamera> {
    Err(NoCamera::Missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_looked_for_in_the_whole_picture() {
        let camera = CodeCamera::new();
        assert!(camera.wait_picture(0, 0).unwrap().is_none());
        // Twice as large as what is drawn, and three bytes at the end of a row mean nothing.
        let (width, height, stride) = (1280usize, 720usize, 1283usize);
        let y: Vec<u8> = (0..stride * height).map(|at| (at % stride % 251) as u8).collect();
        let colour = vec![128; width / 2 * height / 2];
        let frame = CameraFrame {
            width: width as u32,
            height: height as u32,
            y: &y,
            u: &colour,
            v: &colour,
            y_stride: stride,
            uv_stride: width / 2,
            uv_step: 1,
            turn: 0,
        };
        camera.see(&frame);
        let seen = camera.wait_picture(0, 0).unwrap().unwrap();
        assert_eq!((seen.light_width, seen.light_height), (1280, 720));
        assert!(seen.light.iter().enumerate().all(|(at, &l)| l == (at % width % 251) as u8));
        assert_eq!((seen.picture.width, seen.picture.height), (640, 360));
        assert_eq!(seen.picture.rgba.len(), 640 * 360 * 4);
        assert!(camera.wait_picture(seen.picture.number, 0).unwrap().is_none());

        // Nothing is opened for someone who has left already.
        camera.see(&frame);
        camera.stop();
        assert!(camera.wait_picture(seen.picture.number, 60_000).unwrap().is_none());
        camera.film().unwrap();
    }
}
