//! The firmware's boot list: builds our entry, and finds a free number for it.

const ACTIVE: u32 = 1;
const HARD_DRIVE: [u8; 4] = [4, 1, 42, 0];
const GPT: [u8; 2] = [2, 2];
const END: [u8; 4] = [0x7f, 0xff, 4, 0];

pub struct BootPartition {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    pub sector: u64,
    pub id: [u8; 16],
}

fn wide(text: &str) -> impl Iterator<Item = u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)
}

/// The value of a `Boot####` variable that starts the file `path` on `partition`.
pub fn entry(name: &str, partition: &BootPartition, path: &str) -> Vec<u8> {
    let mut device = HARD_DRIVE.to_vec();
    device.extend(partition.number.to_le_bytes());
    device.extend((partition.start / partition.sector).to_le_bytes());
    device.extend((partition.size / partition.sector).to_le_bytes());
    device.extend(partition.id);
    device.extend(GPT);

    let file: Vec<u8> = wide(path).collect();
    device.extend([4, 4]);
    device.extend((file.len() as u16 + 4).to_le_bytes());
    device.extend(file);
    device.extend(END);

    let mut value = ACTIVE.to_le_bytes().to_vec();
    value.extend((device.len() as u16).to_le_bytes());
    value.extend(wide(name));
    value.extend(device);
    value
}

/// The boot order with `number` first. The other entries keep their order.
pub fn order_with(number: u16, order: &[u8]) -> Vec<u8> {
    let others = order
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&n| u16::from_le_bytes(n));
    [number]
        .into_iter()
        .chain(others.filter(|&n| n != number))
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_has_the_layout_of_the_uefi_standard() {
        let partition = BootPartition {
            number: 1,
            start: 1 << 20,
            size: 300 << 20,
            sector: 512,
            id: [7; 16],
        };
        let value = entry("Hi", &partition, r"\a.efi");
        assert_eq!(value[..6], [1, 0, 0, 0, 42 + 18 + 4, 0]);
        assert_eq!(value[6..12], *b"H\0i\0\0\0");
        let device = &value[12..];
        assert_eq!(device.len(), 42 + 18 + 4);
        assert_eq!(device[8..16], 2048u64.to_le_bytes());
        assert_eq!(device[24..40], [7; 16]);
        assert_eq!(device[42..46], [4, 4, 18, 0]);
        assert_eq!(device[60..], END);
    }

    #[test]
    fn our_entry_comes_first_and_the_others_stay() {
        assert_eq!(order_with(3, &[1, 0, 3, 0, 2, 0]), [3, 0, 1, 0, 2, 0]);
        assert_eq!(order_with(0, &[]), [0, 0]);
    }
}
