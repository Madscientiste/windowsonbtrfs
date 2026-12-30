/// `TABLES[n][byte]` is the sum of `byte` with `n` zeros after it. Eight tables take eight bytes per step.
static TABLES: [[u32; 256]; 8] = tables();

// Only runs while it is compiled, so a wrong index would stop the build.
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
const fn tables() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let mut sum = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            sum = sum >> 1 ^ if sum & 1 == 1 { 0x82f6_3b78 } else { 0 };
            bit += 1;
        }
        tables[0][byte] = sum;
        byte += 1;
    }
    let mut zeros = 1;
    while zeros < 8 {
        let mut byte = 0;
        while byte < 256 {
            let sum = tables[zeros - 1][byte];
            tables[zeros][byte] = sum >> 8 ^ tables[0][(sum & 0xff) as usize];
            byte += 1;
        }
        zeros += 1;
    }
    tables
}

fn at(table: &[u32; 256], byte: u8) -> u32 {
    table.get(usize::from(byte)).copied().unwrap_or(0)
}

pub fn crc32c(data: &[u8]) -> u32 {
    let [t0, t1, t2, t3, t4, t5, t6, t7] = &TABLES;
    let (words, rest) = data.as_chunks();
    let mut sum = !0u32;
    for &[a, b, c, d, e, f, g, h] in words {
        let [i, j, k, l] = sum.to_le_bytes();
        sum = at(t7, a ^ i)
            ^ at(t6, b ^ j)
            ^ at(t5, c ^ k)
            ^ at(t4, d ^ l)
            ^ at(t3, e)
            ^ at(t2, f)
            ^ at(t1, g)
            ^ at(t0, h);
    }
    for &byte in rest {
        let [low, ..] = sum.to_le_bytes();
        sum = sum >> 8 ^ at(t0, low ^ byte);
    }
    !sum
}
