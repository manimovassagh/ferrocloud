//! Numbers over time: series of points and the statistics over them.
//! Nothing here knows about AWS: CloudWatch is the way in, and every
//! request and service adds its own series.
//!
//! - `records.rs`: series and their points (one per second) in SQLite,
//!   and how long they're kept.
//! - `statistics.rs`: points gathered into periods, and each period's
//!   count, sum, average, smallest, largest and percentiles.

pub mod records;
pub mod statistics;

pub use records::Datum;
