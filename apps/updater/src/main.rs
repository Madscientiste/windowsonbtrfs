//! Finds new versions of Windows on btrfs. Only a release that the maintainer signed counts.

// The next change adds the commands that use these.
#![allow(dead_code)]

mod key;
mod release;
#[cfg(windows)]
mod web;

fn main() {}
