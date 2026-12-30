//! Reads what Windows and our boot loader wrote about each start of the computer.

pub mod boot_log;
pub mod event;
pub mod facts;
pub mod privacy;
pub mod starts;

#[cfg(test)]
mod tests;
