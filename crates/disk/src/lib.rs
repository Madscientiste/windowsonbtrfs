//! Partition tables and btrfs superblocks, shared by the installer and wob-resize.

// The rules are tested on Linux too, where nothing calls the Windows part.
#![cfg_attr(not(windows), allow(dead_code))]

pub mod backup;
pub mod gpt;
pub mod superblock;
#[cfg(windows)]
pub mod windows;
