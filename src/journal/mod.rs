//! Lines of text over time, with no AWS in it, which CloudWatch Logs is
//! built on: groups of streams of lines, each with its time; searching
//! them with filter patterns, querying them, and counting matches into
//! metrics.
//!
//! - `records.rs`: groups, streams, lines, metric filters and queries in
//!   SQLite, and the rules on them (names, order, keeping).
//! - `pattern.rs`: filter patterns: terms, JSON and fields.
//! - `query.rs`: queries in a useful part of the Logs Insights language.
//! - `regex.rs`: the regular expressions both of those take.

pub mod pattern;
pub mod query;
pub mod records;
pub mod regex;
