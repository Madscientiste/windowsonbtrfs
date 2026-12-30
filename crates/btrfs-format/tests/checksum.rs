//! The checksums must give the values that others published for them.

use btrfs_format::checksum::{blake2b, crc32c, sha256, xxh64};

fn hex(sum: [u8; 32]) -> String {
    sum.map(|byte| format!("{byte:02x}")).concat()
}

#[test]
fn checksums_give_the_published_values() {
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

/// The values come from the Linux kernel (CRC-32C), libxxhash 0.8.1, sha256sum and b2sum. The lengths fill one block of
/// each checksum, stop just before and after it, and leave every kind of rest.
#[test]
fn long_inputs_give_the_values_of_other_programs() {
    let known = [
        (
            63,
            0x7a87_3004,
            0xe26a_a9e2_a95f_8e4f,
            "29af2686fd53374a36b0846694cc342177e428d1647515f078784d69cdb9e488",
            "29e41a64fbdd2fd27612228623c0702222bf367451e7324287f181cb3dcf7237",
        ),
        (
            64,
            0xfb6d_36eb,
            0xf7c6_7301_db67_13f0,
            "fdeab9acf3710362bd2658cdc9a29e8f9c757fcf9811603a8c447cd1d9151108",
            "10d8e6d534b00939843fe9dcc4dae48cdf008f6b8b2b82b156f5404d874887f5",
        ),
        (
            127,
            0x6c31_bd0c,
            0x464d_0858_10ce_0199,
            "92ca0fa6651ee2f97b884b7246a562fa71250fedefe5ebf270d31c546bfea976",
            "f2fe67ff342e21b8f45e8f2e0bcd1d9243245d50ee6c78042e9c491388791c72",
        ),
        (
            128,
            0x30d9_c515,
            0x7a7f_e146_47b9_ab92,
            "471fb943aa23c511f6f72f8d1652d9c880cfa392ad80503120547703e56a2be5",
            "c3582f71ebb2be66fa5dd750f80baae97554f3b015663c8be377cfcb2488c1d1",
        ),
        (
            129,
            0xf514_629f,
            0x0ba2_5dfd_6e89_1fcf,
            "5099c6a56203f9687f7d33f4bfdf576d31dc91f6b695ecea38b2770c87631135",
            "f7f3c46ba2564ff4c4c162da1f5b605f9f1c4aa6a20652a9f9a337c1a2f5b9c9",
        ),
        (
            303,
            0x054c_7c8f,
            0x4aa0_75ae_41df_8432,
            "742d1baa2ad289d625316ad8a58d962c85741110d1185df6de352d83361e641e",
            "f7069474aee257f401723603f5b8d66e71058d1b10ea37f478f88c79c226a6fa",
        ),
    ];
    for (length, crc, xxh, sha, blake) in known {
        let data: Vec<u8> = (0..=250).cycle().take(length).collect();
        assert_eq!(crc32c(&data), crc, "CRC-32C of {length} bytes");
        assert_eq!(xxh64(&data), xxh, "xxHash64 of {length} bytes");
        assert_eq!(hex(sha256(&data)), sha, "SHA-256 of {length} bytes");
        assert_eq!(hex(blake2b(&data)), blake, "BLAKE2b of {length} bytes");
    }
}
