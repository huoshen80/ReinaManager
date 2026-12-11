#![forbid(unsafe_code)]

mod provider;
mod providers;
mod transport;

#[cfg(test)]
mod tests;

pub(crate) mod commands;
pub(crate) use provider::Source;
pub(crate) use transport::{Error, Result};
