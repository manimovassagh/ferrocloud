//! Database servers, with no AWS in it, which RDS is built on: each one a
//! real PostgreSQL, MySQL or MariaDB server running in a container of its
//! official image, its data in a volume, and snapshots as copies of that
//! volume.
//!
//! Asking for something (a new server, a stop) only changes its record;
//! the runner then does it, on its own, and moves the record on.
//!
//! - `records.rs`: the servers and snapshots, kept in SQLite.
//! - `engines.rs`: each engine's image, versions, data folder, set-up and
//!   the commands run in it.
//! - `runner.rs`: the loop that starts each step, and clears away what's
//!   left of deleted ones.
//! - `steps.rs`: the steps: make, start, stop, reboot, change, delete,
//!   snapshot, and measure.

pub mod engines;
pub mod records;
pub mod runner;
mod steps;

pub use engines::Kind;
pub use records::{Database, Problem, Snapshot};
pub use runner::Runner;

/// A server is being made.
pub const CREATING: &str = "creating";
/// It takes connections.
pub const AVAILABLE: &str = "available";
pub const STOPPING: &str = "stopping";
pub const STOPPED: &str = "stopped";
pub const STARTING: &str = "starting";
pub const REBOOTING: &str = "rebooting";
/// A change is being made: a new port, a new password.
pub const MODIFYING: &str = "modifying";
pub const DELETING: &str = "deleting";
/// A snapshot of it is being taken.
pub const BACKING_UP: &str = "backing-up";
/// It couldn't be made; its note says why.
pub const FAILED: &str = "failed";
