#![forbid(unsafe_code)]

mod provider;
mod providers;
mod transport;

#[cfg(test)]
mod tests;

pub(crate) mod commands;
pub(crate) mod lookup;
pub(crate) mod service;

pub(crate) use provider::Source;
