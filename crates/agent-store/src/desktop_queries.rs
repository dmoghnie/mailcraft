//! Operations originating from the private desktop storage channel.
mod channels;
mod desktop;
mod local;
mod notices;

pub use desktop::call;
pub use notices::{Notice, subscribe};
