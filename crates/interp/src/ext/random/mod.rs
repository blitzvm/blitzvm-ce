//! PHP's random extension: the functions `rand`, `mt_rand`, `random_int` and
//! friends, the engines and the `Randomizer`.

mod classes;
mod engine;
pub mod functions;
mod gamma;
mod mt19937;
pub mod sampling;

pub use classes::{clone_state, methods};
pub use engine::system_bytes;
pub use functions::register;

pub const PRELUDE: &str = include_str!("random.php");
