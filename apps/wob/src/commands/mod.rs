//! Each command returns whether everything passed, or an error when it could not run at all.

pub mod build;
pub mod changed;
pub mod pr;
pub mod prove;
pub mod setup;
pub mod status;
pub mod test;
pub mod try_script;
pub mod vm;
