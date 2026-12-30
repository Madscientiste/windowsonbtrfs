//! How btrfs looks on a disk. For now, only its checksums.
//!
//! Damaged data gives an error, never a panic.

#![no_std]

pub mod checksum;
