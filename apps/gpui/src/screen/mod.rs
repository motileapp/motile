//! The thread's server's screen, live: in the panel's Screen tab, over the whole window, in a box
//! floating over the thread, and in a window of its own above the other apps. Its pointer, scroll and keys go to
//! the server, as in Screen Sharing.

pub mod float;
pub mod full_screen;
pub mod geometry;
pub mod keys;
pub mod picture;
pub mod stream;
#[cfg(target_os = "macos")]
mod videotoolbox;
pub mod window;

/// The picture's size in pixels, in steps, so that a window being resized doesn't ask the server
/// for every size it passes.
pub fn pixels(width: f32, height: f32, scale: f32) -> (u32, u32) {
    const STEP: f32 = 64.;
    let stepped = |length: f32| ((length * scale / STEP).ceil().max(1.) * STEP) as u32;
    (stepped(width), stepped(height))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_size_asked_for_goes_up_in_steps() {
        assert_eq!(super::pixels(300., 200., 2.), (640, 448));
        assert_eq!(super::pixels(320., 192., 2.), (640, 384));
        assert_eq!(super::pixels(0., 0., 1.), (64, 64));
    }
}
