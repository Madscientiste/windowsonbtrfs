const START: [u64; 8] = [
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
];

/// The order of the words in each round. Rounds 11 and 12 are the first two again.
#[rustfmt::skip]
const ORDER: [[u8; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

/// Mixes four numbers of the state with two words of the block.
macro_rules! mix {
    ($v:ident, $a:literal, $b:literal, $c:literal, $d:literal, $x:expr, $y:expr) => {
        $v[$a] = $v[$a].wrapping_add($v[$b]).wrapping_add($x);
        $v[$d] = ($v[$d] ^ $v[$a]).rotate_right(32);
        $v[$c] = $v[$c].wrapping_add($v[$d]);
        $v[$b] = ($v[$b] ^ $v[$c]).rotate_right(24);
        $v[$a] = $v[$a].wrapping_add($v[$b]).wrapping_add($y);
        $v[$d] = ($v[$d] ^ $v[$a]).rotate_right(16);
        $v[$c] = $v[$c].wrapping_add($v[$d]);
        $v[$b] = ($v[$b] ^ $v[$c]).rotate_right(63);
    };
}

fn compress(state: &mut [u64; 8], block: &[u8], count: u64, last: bool) {
    let mut bytes = [0; 128];
    for (to, from) in bytes.iter_mut().zip(block) {
        *to = *from;
    }
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(bytes.as_chunks().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let [s0, s1, s2, s3, s4, s5, s6, s7] = *state;
    let [i0, i1, i2, i3, i4, i5, i6, i7] = START;
    let end = if last { !0 } else { 0 };
    #[rustfmt::skip]
    let mut v = [
        s0, s1, s2, s3, s4, s5, s6, s7,
        i0, i1, i2, i3, i4 ^ count, i5, i6 ^ end, i7,
    ];
    for order in ORDER.iter().chain(ORDER.iter().take(2)) {
        let w = order.map(|at| words.get(usize::from(at)).copied().unwrap_or(0));
        mix!(v, 0, 4, 8, 12, w[0], w[1]);
        mix!(v, 1, 5, 9, 13, w[2], w[3]);
        mix!(v, 2, 6, 10, 14, w[4], w[5]);
        mix!(v, 3, 7, 11, 15, w[6], w[7]);
        mix!(v, 0, 5, 10, 15, w[8], w[9]);
        mix!(v, 1, 6, 11, 12, w[10], w[11]);
        mix!(v, 2, 7, 8, 13, w[12], w[13]);
        mix!(v, 3, 4, 9, 14, w[14], w[15]);
    }
    let (low, high) = v.split_at(8);
    for (sum, (x, y)) in state.iter_mut().zip(low.iter().zip(high)) {
        *sum ^= x ^ y;
    }
}

/// BLAKE2b with 32 bytes of output and no key.
pub fn blake2b(data: &[u8]) -> [u8; 32] {
    let mut state = START;
    state[0] ^= 0x0101_0020;
    let mut rest = data;
    let mut count = 0u64;
    loop {
        let (block, after) = rest.split_at_checked(128).unwrap_or((rest, &[]));
        count = count.wrapping_add(block.len() as u64);
        compress(&mut state, block, count, after.is_empty());
        if after.is_empty() {
            break;
        }
        rest = after;
    }
    let mut sum = [0; 32];
    for (to, word) in sum.as_chunks_mut().0.iter_mut().zip(state) {
        *to = word.to_le_bytes();
    }
    sum
}
