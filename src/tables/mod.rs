//! Tables of items with keys, secondary indexes, conditions and expiry.
//! Nothing here knows about AWS: DynamoDB is the way in.
//!
//! - `number.rs`: exact decimal numbers, compared and added without
//!   floating point.
//! - `value.rs`: an item's values and their typed JSON, sizes, order.
//! - `expression.rs`: the expression language (conditions, updates,
//!   projections) parsed into trees, with placeholders filled in.
//! - `evaluate.rs`: running those trees against an item.
//! - `records.rs`: tables, items and index rows in SQLite, and expiry.

pub mod evaluate;
pub mod expression;
pub mod number;
pub mod records;
pub mod value;
