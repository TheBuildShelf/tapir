//! Prismcap engine: capture-card capture, recording, instant replay and live streaming on Windows (Media Foundation).
//! On other systems a stub with the same API is compiled so the UI crate can be type-checked anywhere.

pub mod dsp;
pub mod pixels;
pub mod types;
pub use types::*;

#[cfg(windows)]
#[macro_use]
pub mod util;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use stub::*;
