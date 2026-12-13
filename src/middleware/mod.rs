//! HTTP middleware applied to every route by [`crate::apply_layers`] (design §8.1, §8.2).

pub mod access_log;
pub mod compression;
pub mod metrics;
pub mod request_id;
pub mod security_headers;
