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

/// The boot order with `number` after every other system, so the computer still starts what it started before. The
/// entries behind it are the firmware's own, such as the network. The others keep their order.
pub fn order_with(number: u16, order: &[u8], is_system: impl Fn(u16) -> bool) -> Vec<u8> {
    let mut all: Vec<u16> = order
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&n| u16::from_le_bytes(n))
        .filter(|&n| n != number)
        .collect();
    let at = all.iter().rposition(|&n| is_system(n)).map_or(0, |n| n + 1);
    all.insert(at, number);
    all.into_iter().flat_map(u16::to_le_bytes).collect()
}

/// Whether the value of a `Boot####` variable starts a file on a disk, as an installed system does.
pub fn is_system(value: &[u8]) -> bool {
    let end_of_name = value.get(6..).and_then(|name| {
        let end = name.as_chunks::<2>().0.iter().position(|&c| c == [0, 0])?;
        Some(6 + (end + 1) * 2)
    });
    let Some(mut path) = end_of_name.and_then(|start| value.get(start..)) else {
        return false;
    };
    while let Some((&[kind, subtype, low, high], _)) = path.split_first_chunk::<4>() {
        match (kind, subtype) {
            (4, 4) => return true,
            (0x7f, _) => return false,
            _ => {}
        }
        let size = usize::from(u16::from_le_bytes([low, high]));
        match path.get(size.max(4)..) {
            Some(rest) => path = rest,
            None => return false,
        }
    }
    false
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
    fn our_entry_comes_after_the_other_systems() {
        let systems = |n| n == 1 || n == 2;
        assert_eq!(
            order_with(3, &[1, 0, 3, 0, 2, 0, 9, 0], systems),
            [1, 0, 2, 0, 3, 0, 9, 0]
        );
        assert_eq!(order_with(3, &[9, 0], systems), [3, 0, 9, 0]);
        assert_eq!(order_with(0, &[], systems), [0, 0]);
    }

    #[test]
    fn only_a_file_on_a_disk_is_a_system() {
        let partition = BootPartition {
            number: 1,
            start: 1 << 20,
            size: 300 << 20,
            sector: 512,
            id: [7; 16],
        };
        let limine = entry("Limine", &partition, r"\limine.efi");
        assert!(is_system(&limine));
        // A network card, a whole disk, and values that are cut off.
        assert!(!is_system(b"\x01\0\0\0\x04\0N\0\0\0\x7f\xff\x04\0"));
        assert!((0..limine.len() - 30).all(|end| !is_system(&limine[..end])));
        assert!(!is_system(&[1, 0, 0, 0, 4, 0, 0, 0, 4, 1, 0, 0]));
    }
}
