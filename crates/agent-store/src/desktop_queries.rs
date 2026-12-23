//! Operations originating from the private desktop storage channel.
mod channels;
mod desktop;
mod documents;
mod hub;
mod local;
pub mod meanings;
mod notices;
mod scripts;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub mod tables;
mod tasks;

pub use desktop::call;
pub use notices::{Notice, subscribe};
