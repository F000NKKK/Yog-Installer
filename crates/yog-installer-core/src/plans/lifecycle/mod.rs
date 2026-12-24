//! A profile-scoped, bounded lifecycle transition around the installer transaction.
mod command;
mod maintenance;
mod transition;

pub use transition::Transition;

#[cfg(all(test, unix))]
mod tests;
