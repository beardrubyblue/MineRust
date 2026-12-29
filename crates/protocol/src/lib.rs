//! Minecraft Java Edition 1.21.1 packet formats, grouped by protocol state.

#[cfg(feature = "server")]
pub mod configuration;
pub mod handshake;
pub mod login;
pub mod status;
mod wire;

pub const GAME_VERSION: &str = "1.21.1";
pub const PROTOCOL_VERSION: i32 = 767;
