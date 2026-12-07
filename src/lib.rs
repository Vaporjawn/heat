//! `heat`: why is my Mac hot?
//!
//! The binary is a thin shell over this library so every piece is unit-testable:
//! `group` (who started what), `verdict` (the sentence), `render` (the terminal
//! text) and `throttle` (the reversible background-priority switch).

pub mod cli;
pub mod fans;
pub mod group;
pub mod model;
pub mod procs;
pub mod render;
pub mod snapshot;
pub mod thermal;
pub mod throttle;
pub mod verdict;
pub mod watch;
