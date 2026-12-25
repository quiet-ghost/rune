//! Windows: an app's own pictures on the window's video layers, so playing them redraws nothing
//! in the window.
//!
//! The app has a render thread that presents on a swap chain made on a DirectComposition surface
//! handle, or pushes each picture to a [`NativeSurface`] for the window to draw. An [`AppLayer`]
//! on that surface tells it which. The window calls every method on its own thread; the render
//! thread answers through whatever state the two share. The window uses the layer once the video's
//! place holds still, punching that place out of its own pixels, and goes back to drawing while it
//! moves. A surface with a player keeps the player's layer and never asks the app's.
//!
//! - The window lays the layer out from the surface's latest picture, so push one first and keep
//!   it (and its shared texture openable) while layered. [`NativeSurface::clear`] ends the layer.
//!   A picture of another shape needs a push for the window to follow it.
//! - Keep a surface handle you returned open until a later [`AppLayer::ask`] has returned another
//!   one or none: the window makes its visual from it. Give every new surface a new
//!   [`LayerSurface::id`], as Windows often gives a new handle a closed one's value.
//! - Nothing draws a frame while layered. If `showing` stops holding, wake the window (push a
//!   picture) so it takes the pictures back.
//! - The layer shows what's presented on it: [`NativeSurface::set_mirrored`] doesn't reach it.
//! - The surface holds the layer strongly: a layer that holds the surface is freed only once
//!   `set_app_layer(None)` lets it go.
//!
//! ```no_run
//! use rune_media::NativeSurface;
//! use rune_media::native_surface::{AppLayer, LayerStatus};
//! use std::sync::{Arc, Mutex};
//!
//! #[derive(Default)]
//! struct Film {
//!     /// What the window last asked, for the render thread.
//!     asked: Mutex<Option<(u32, u32)>>,
//!     /// What the render thread has made of it.
//!     status: Mutex<LayerStatus>,
//! }
//!
//! impl AppLayer for Film {
//!     fn ask(&self, size: Option<(u32, u32)>) -> LayerStatus {
//!         *self.asked.lock().unwrap() = size;
//!         let status = *self.status.lock().unwrap();
//!         LayerStatus { showing: status.showing && size.is_some(), ..status }
//!     }
//!     fn showing(&self, size: (u32, u32)) -> bool {
//!         *self.asked.lock().unwrap() == Some(size) && self.status.lock().unwrap().showing
//!     }
//!     fn take_back(&self, _surface: &NativeSurface) {
//!         // Have the render thread push the current picture, and wait for it.
//!     }
//!     fn refused(&self, why: &str) {
//!         self.status.lock().unwrap().refused = true;
//!         eprintln!("the window draws the video: {why}");
//!     }
//! }
//!
//! let surface = NativeSurface::new();
//! surface.set_app_layer(Some(Arc::new(Film::default())));
//! ```

pub use crate::video::LayerStatus;
pub use crate::video::LayerSurface;

use super::{NativeSurface, next_revision};
use std::sync::Arc;

/// An app's side of a video layer under the window (see the module docs).
pub trait AppLayer: Send + Sync + 'static {
    /// The window wants the pictures presented at `size` device pixels on the layer, or (None)
    /// pushed to the surface. Asked on the window's thread for every frame that draws the surface
    /// once it holds a picture, at times twice in one frame; must return at once.
    fn ask(&self, size: Option<(u32, u32)>) -> LayerStatus;
    /// Whether the layer still shows the pictures at `size`. Changes nothing.
    fn showing(&self, size: (u32, u32)) -> bool;
    /// The window draws the pictures from this frame on: push the current one to `surface` before
    /// returning, or the frame shows the last one pushed. May wait a few milliseconds.
    fn take_back(&self, surface: &NativeSurface);
    /// The window can't show the layer, and why. It isn't asked for again until `ask` says it
    /// isn't refused.
    fn refused(&self, why: &str);
}

impl NativeSurface {
    /// Lets the window show this surface's pictures on a layer the app presents on, or (None)
    /// only ever draw them. Clones share it.
    pub fn set_app_layer(&self, layer: Option<Arc<dyn AppLayer>>) {
        let (old, wake) = {
            let mut s = self.0.lock().unwrap();
            if s.app_layer.is_none() && layer.is_none() {
                return;
            }
            // Or a resting window would skip the frame that asks.
            s.revision = next_revision();
            (std::mem::replace(&mut s.app_layer, layer), s.waker.clone())
        };
        drop(old); // Its drop may use this surface.
        if let Some(wake) = wake {
            wake();
        }
    }
    #[doc(hidden)]
    pub fn app_layer(&self) -> Option<Arc<dyn AppLayer>> {
        self.0.lock().unwrap().app_layer.clone()
    }
}
