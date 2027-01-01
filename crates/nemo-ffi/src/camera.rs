//! The camera of a computer. A phone has its own way, and gives its pictures to `push_camera`.

use std::sync::Arc;

use nemo_core::Call;

/// Why there are no pictures.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub(crate) enum NoCamera {
    Missing,
    NotAllowed,
    Failed,
}

/// Films until the camera is turned off, or the call is over. Waits as long.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn film(call: &Arc<Call>) -> Result<(), NoCamera> {
    use std::ffi::{c_int, c_void};
    use std::slice::from_raw_parts;

    use nemo_core::video::CameraFrame;

    type GoesOn = extern "C" fn(*const c_void) -> bool;
    type Frame = extern "C" fn(
        *const c_void,
        u32,
        u32,
        *const u8,
        *const u8,
        *const u8,
        usize,
        usize,
        usize,
    );

    extern "C" {
        /// Calls `goes_on` many times a second, and `frame` for every picture, from any thread.
        /// Neither is called after it has returned.
        fn nemo_camera_run(call: *const c_void, goes_on: GoesOn, frame: Frame) -> c_int;
    }

    extern "C" fn goes_on(call: *const c_void) -> bool {
        // SAFETY: `film` has the call until `nemo_camera_run` returns.
        let call = unsafe { &*call.cast::<Call>() };
        call.films()
    }

    extern "C" fn frame(
        call: *const c_void,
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
        let (call, y, u, v) = unsafe {
            let rows = height as usize;
            let colours = (uv_stride * (rows / 2)).saturating_sub(uv_step - 1);
            (
                &*call.cast::<Call>(),
                from_raw_parts(y, y_stride * rows),
                from_raw_parts(u, colours),
                from_raw_parts(v, colours),
            )
        };
        call.push_camera(&CameraFrame {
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

    // SAFETY: both functions are as declared, and `call` outlives this.
    match unsafe { nemo_camera_run(Arc::as_ptr(call).cast(), goes_on, frame) } {
        0 => Ok(()),
        1 => Err(NoCamera::Missing),
        2 => Err(NoCamera::NotAllowed),
        _ => Err(NoCamera::Failed),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn film(_: &Arc<Call>) -> Result<(), NoCamera> {
    Err(NoCamera::Missing)
}
