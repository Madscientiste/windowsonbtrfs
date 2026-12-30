//! How btrfs looks on a disk: index blocks and checksums.
//!
//! Damaged data gives an error, never a panic.

#![no_std]

pub mod block;
pub mod checksum;
mod fields;
