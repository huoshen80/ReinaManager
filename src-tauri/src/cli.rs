mod catalog;
mod dispatch;
#[cfg(test)]
mod management_tests;
mod metadata;
pub(crate) mod server;
#[cfg(test)]
mod tests;

pub(crate) use server::{pause_database, shutdown, start};

#[cfg(test)]
mod transport_tests;
