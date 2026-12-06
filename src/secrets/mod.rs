//! Named values with versions: passwords, keys, settings. Nothing here
//! knows about AWS: Secrets Manager and Parameter Store are two ways in,
//! each in its own space.
//!
//! - `records.rs`: entries and their versions in SQLite, and the rules:
//!   numbered versions, labels on one version at a time, and entries
//!   that go at a set time.

pub mod records;

pub use records::{Entry, NewVersion, Problem, Secret, Version};
