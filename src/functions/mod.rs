//! Running code on request, with no AWS in it, which Lambda is built on:
//! each request handed to a container of a runtime image that asks for
//! it over the runtime API, the containers kept warm and used again, and
//! what they print kept.
//!
//! - `pool.rs`: environments: made when needed (a cold start), used
//!   again, limited in number and time, cleared when idle; what they
//!   print.
//! - `runtime.rs`: the runtime API each environment's code calls for
//!   requests and answers with.
//! - `reach.rs`: how a container reaches ferrocloud.
//! - `zip.rs`: reading the zip archives code comes in.
//! - `sha256.rs`: the digest code is known by.

pub mod pool;
pub mod reach;
pub mod runtime;
pub mod sha256;
pub mod zip;
