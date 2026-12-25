//! What's chosen and carried out: the Modify window's selection, versions'
//! needs, the plan run, its progress, what the window shows.

pub mod compat;
pub mod engine;
pub mod fingerprint;
pub mod lifecycle;
pub mod operation;
pub mod overview;
pub mod ownership;
pub mod progress;
mod retirement;
pub mod selection;
mod upgrade;
pub mod version_choices;
mod version_scoped;
pub mod versioned;

#[cfg(test)]
mod version_scoped_tests;

#[cfg(test)]
mod release_support_tests;

#[cfg(test)]
mod automatic_versions_tests;
