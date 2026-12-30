//! Checks index blocks that mkfs.btrfs made, then damages them. tests/blocks/make.sh made the files.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use btrfs_format::{
    block::{Damage, Expected, Header, Item, Pointer, check},
    checksum::{Checksum, blake2b, crc32c, sha256, xxh64},
};

const FSID: [u8; 16] = [
    0x6b, 0x1f, 0x0c, 0x5a, 0x2d, 0x3e, 0x4f, 0x60, 0x81, 0x92, 0xa3, 0xb4, 0xc5, 0xd6, 0xe7, 0xf8,
];

struct Sample {
    block: Vec<u8>,
    checksum: Checksum,
    address: u64,
    leaf: bool,
}

impl Sample {
    fn check(&self) -> Result<Header, Damage> {
        let expected = Expected {
            checksum: self.checksum,
            address: self.address,
            fsid: &FSID,
        };
        check(&self.block, &expected)
    }

    fn damage(&self) -> Option<Damage> {
        self.check().err()
    }

    /// Changes bytes and makes the checksum right again, so that the check gets past it.
    fn with(&self, at: usize, bytes: &[u8]) -> Self {
        let mut block = self.block.clone();
        block[at..at + bytes.len()].copy_from_slice(bytes);
        sign(&mut block, self.checksum);
        Self { block, ..*self }
    }

    fn entry(&self, n: usize) -> usize {
        let size = if self.leaf { Item::SIZE } else { Pointer::SIZE };
        Header::SIZE + n * size
    }
}

fn sign(block: &mut [u8], checksum: Checksum) {
    let (stored, data) = block.split_at_mut(32);
    match checksum {
        Checksum::Crc32c => stored[..4].copy_from_slice(&crc32c(data).to_le_bytes()),
        Checksum::Xxh64 => stored[..8].copy_from_slice(&xxh64(data).to_le_bytes()),
        Checksum::Sha256 => stored.copy_from_slice(&sha256(data)),
        Checksum::Blake2b => stored.copy_from_slice(&blake2b(data)),
    }
}

fn samples() -> Vec<Sample> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/blocks");
    let samples: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|end| end == "bin"))
        .map(|path| {
            let name: Vec<_> = path
                .file_stem()
                .unwrap()
                .to_str()
                .unwrap()
                .split('-')
                .collect();
            let [kind, level, address] = name[..] else {
                panic!("{path:?}")
            };
            let number = ["crc32c", "xxhash", "sha256", "blake2"]
                .iter()
                .position(|k| *k == kind);
            Sample {
                block: std::fs::read(&path).unwrap(),
                checksum: Checksum::from_number(number.unwrap() as u16).unwrap(),
                address: address.parse().unwrap(),
                leaf: level == "leaf",
            }
        })
        .collect();
    assert_eq!(samples.len(), 8);
    samples
}

#[test]
fn good_blocks_pass() {
    for sample in samples() {
        let header = sample.check().unwrap_or_else(|damage| panic!("{damage:?}"));
        assert_eq!(header.level, u8::from(!sample.leaf));
        assert!(header.count > 1);
    }
}

#[test]
fn any_changed_byte_breaks_the_checksum() {
    for sample in samples() {
        for at in (0..4).chain(32..sample.block.len()) {
            let mut block = sample.block.clone();
            block[at] ^= 0x40;
            let changed = Sample { block, ..sample };
            assert_eq!(changed.damage(), Some(Damage::Checksum), "byte {at}");
        }
    }
}

#[test]
fn each_damaged_field_is_found() {
    for sample in samples() {
        let room = sample.block.len() - Header::SIZE;
        let size = sample.entry(1) - sample.entry(0);
        let too_many = (room / size + 1) as u32;
        let second_key = &sample.block[sample.entry(1)..][..17];
        let cases = [
            (
                48,
                &(sample.address + 4096).to_le_bytes()[..],
                Damage::Address,
            ),
            (32, &[0; 16], Damage::FileSystem),
            (100, &[8], Damage::Level),
            (96, &too_many.to_le_bytes(), Damage::Count),
            (96, &u32::MAX.to_le_bytes(), Damage::Count),
            (sample.entry(0), second_key, Damage::Order),
            (sample.entry(0), &[0xff; 17], Damage::Order),
        ];
        for (at, bytes, damage) in cases {
            assert_eq!(sample.with(at, bytes).damage(), Some(damage), "byte {at}");
        }

        let empty = sample.with(96, &[0; 4]).damage();
        assert_eq!(
            empty,
            if sample.leaf {
                None
            } else {
                Some(Damage::Count)
            }
        );
        if !sample.leaf {
            continue;
        }
        let count = u32::from_le_bytes(sample.block[96..100].try_into().unwrap()) as usize;
        let table = (count * Item::SIZE) as u32;
        // The first number is where the data starts, the second one its size.
        let places = [
            (table - 1, 1),
            (room as u32, 1),
            (table, room as u32 - table + 1),
            (u32::MAX, u32::MAX),
        ];
        for (start, length) in places {
            let bytes = [start.to_le_bytes(), length.to_le_bytes()].concat();
            let changed = sample.with(sample.entry(1) + 17, &bytes);
            assert_eq!(changed.damage(), Some(Damage::Item), "{start} {length}");
        }
        let bytes = [table, room as u32 - table].map(u32::to_le_bytes).concat();
        assert_eq!(sample.with(sample.entry(1) + 17, &bytes).damage(), None);
    }
}

#[test]
fn a_short_block_is_refused() {
    for sample in samples() {
        for length in 0..Header::SIZE {
            let block = sample.block[..length].to_vec();
            assert_eq!(Sample { block, ..sample }.damage(), Some(Damage::Size));
        }
    }
}

/// Checks 50,000 blocks that hold random bytes. One kind of checksum per test, so that they run at once.
fn try_random_bytes(checksum: Checksum) {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut samples = samples();
    samples.retain(|sample| sample.checksum == checksum);
    let mut found = [0; 8];
    for round in 0..50_000 {
        // One in four is all noise. The others are good blocks with up to four changed bytes near the start.
        let sample = &samples[random() as usize % samples.len()];
        let mut block = sample.block.clone();
        if round % 4 == 0 {
            block = (0..random() % 600).map(|_| random() as u8).collect();
        } else {
            for _ in 0..=random() % 4 {
                let at = 32 + random() as usize % 400;
                block[at] = random() as u8;
            }
        }
        if block.len() > 32 && round % 8 != 0 {
            sign(&mut block, checksum);
        }
        if let Some(damage) = (Sample { block, ..*sample }).damage() {
            found[damage as usize] += 1;
        }
    }
    assert!(found.iter().all(|&times| times > 0), "{found:?}");
}

#[test]
fn random_bytes_with_crc32c_never_panic() {
    try_random_bytes(Checksum::Crc32c);
}

#[test]
fn random_bytes_with_xxh64_never_panic() {
    try_random_bytes(Checksum::Xxh64);
}

#[test]
fn random_bytes_with_sha256_never_panic() {
    try_random_bytes(Checksum::Sha256);
}

#[test]
fn random_bytes_with_blake2b_never_panic() {
    try_random_bytes(Checksum::Blake2b);
}
