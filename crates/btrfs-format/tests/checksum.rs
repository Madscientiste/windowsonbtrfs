//! The checksums must give the values that others published for them.

use btrfs_format::checksum::{blake2b, crc32c, sha256, xxh64};

#[test]
fn checksums_give_the_published_values() {
    let hex = |sum: [u8; 32]| sum.map(|byte| format!("{byte:02x}")).concat();
    assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    assert_eq!(xxh64(b""), 0xef46_db37_51d8_e999);
    assert_eq!(xxh64(b"abc"), 0x44bc_2cf5_ad77_0999);
    assert_eq!(
        hex(sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(blake2b(b"")),
        "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8"
    );
    assert_eq!(
        hex(blake2b(b"abc")),
        "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319"
    );
}
