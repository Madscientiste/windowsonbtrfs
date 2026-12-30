//! Reads what Windows and our boot loader wrote about each start of the computer.

mod answer;
pub mod boot_log;
pub mod event;
pub mod facts;
pub mod gather;
#[cfg(windows)]
pub mod live;
pub mod privacy;
pub mod report;
pub mod starts;
pub mod text;

#[cfg(test)]
mod tests;
