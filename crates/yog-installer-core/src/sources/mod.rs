//! Where things come from: the catalog and its channel, sources' releases,
//! what's newest, HTTPS, downloads.

mod adoptium;
pub mod catalog;
pub mod channel;
pub mod channel_state;
pub mod download;
pub mod github_auth;
pub mod http;
pub mod latest;
pub mod lifecycle;
pub(crate) mod registry;
pub mod releases;
