//! The border of the driver: turns its C calls into calls of the btrfs core.

#![no_std]

use core::{ffi::c_char, slice};

use btrfs_format::{
    block::{Damage, Expected, check},
    checksum::Checksum,
};

/// Checks an index block. The answer is NULL when it is right, and else the reason, as a text that stays.
///
/// # Safety
/// `block` must be readable for `size` bytes and `fsid` for 16, and nobody may change them meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn core_check_block(
    block: *const u8,
    size: usize,
    address: u64,
    fsid: *const u8,
    checksum: u16,
) -> *const c_char {
    let Some(checksum) = Checksum::from_number(checksum) else {
        return c"unknown kind of checksum".as_ptr();
    };
    let (block, fsid) = unsafe { (slice::from_raw_parts(block, size), &*fsid.cast()) };
    let expected = Expected { checksum, address, fsid };
    let reason = match check(block, &expected) {
        Ok(_) => return core::ptr::null(),
        Err(Damage::Size) => c"block too small",
        Err(Damage::Checksum) => c"wrong checksum",
        Err(Damage::Address) => c"wrong address",
        Err(Damage::FileSystem) => c"wrong file system id",
        Err(Damage::Level) => c"wrong level",
        Err(Damage::Count) => c"wrong number of items",
        Err(Damage::Item) => c"item outside the block",
        Err(Damage::Order) => c"keys out of order",
    };
    reason.as_ptr()
}

unsafe extern "C" {
    // Nobody has this function, so a driver with a panic in it can't be linked. build.sh looks for the name too.
    fn panic_in_the_core() -> !;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { panic_in_the_core() }
}
