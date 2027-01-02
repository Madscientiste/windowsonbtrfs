//! What the firmware says about Secure Boot. Pure code, tested on Linux.

/// EFI_CERT_X509_GUID, as it is in memory.
const X509: [u8; 16] = [
    0xa1, 0x59, 0xc0, 0xa5, 0xe4, 0x94, 0xa7, 0x4a, 0x87, 0xb5, 0xab, 0x15, 0x5c, 0x2b, 0xf0, 0x72,
];

/// Whether Secure Boot is on, from the variable "SecureBoot". A firmware without that variable has no Secure Boot.
/// None when the value is unclear: an unsigned boot loader may then not start.
pub fn is_on(value: Option<&[u8]>) -> Option<bool> {
    match value {
        Some([1]) => Some(true),
        Some([0]) | None => Some(false),
        _ => None,
    }
}

/// The certificates in the variable "db". A part that makes no sense ends the list.
pub fn certificates(mut list: &[u8]) -> Vec<Vec<u8>> {
    let mut found = vec![];
    // Each part: its kind, its size, the size of its head, and the size of one entry.
    while let Some(head) = list.get(..28) {
        let number = |at: usize| {
            u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize
        };
        let (size, start, each) = (number(16), 28usize.saturating_add(number(20)), number(24));
        let Some(entries) = list.get(start..size).filter(|_| each > 16) else {
            break;
        };
        if head[..16] == X509 {
            // The first 16 bytes of an entry say who added it.
            found.extend(entries.chunks_exact(each).map(|entry| entry[16..].to_vec()));
        }
        list = &list[size..];
    }
    found
}

/// Whether the boot loader that runs can do this, from the variable it leaves: a version, what it can do, and a text.
pub fn loader_can(mark: &[u8], what: u32) -> bool {
    mark.len() == 64
        && mark[..4] == 1u32.to_le_bytes()
        && u32::from_le_bytes([mark[4], mark[5], mark[6], mark[7]]) & what != 0
}

/// Whether `fallback` is an older loader of ours that leaves a mark, and `mark` names `loader`. A fallback without a mark,
/// from v0.1.0, can start Windows after `loader` failed. The mark then still names `loader`, so that fallback stays.
pub fn is_old_copy(fallback: &[u8], loader: &[u8], mark: &[u8]) -> bool {
    let leaves_mark: Vec<u8> = "WindowsOnBtrfsLoader"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let has = |file: &[u8], text: &[u8]| file.windows(text.len()).any(|part| part == text);
    let build = mark
        .get(8..64)
        .and_then(|text| text.split(|b| *b == 0).next())
        .filter(|build| !build.is_empty());
    fallback != loader
        && has(fallback, &leaves_mark)
        && build.is_some_and(|build| has(loader, build))
}

/// The head that Windows wants before a policy: an octet string, with its size in two bytes.
pub fn in_octets(policy: &[u8]) -> Option<Vec<u8>> {
    let size = u16::try_from(policy.len()).ok().filter(|n| *n >= 256)?;
    Some([&[4, 0x82], &size.to_be_bytes()[..], policy].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_counts() {
        assert_eq!(is_on(Some(&[1])), Some(true));
        assert_eq!(is_on(Some(&[0])), Some(false));
        assert_eq!(is_on(None), Some(false));
        for unclear in [&[][..], &[2], &[0, 0]] {
            assert_eq!(is_on(Some(unclear)), None);
        }
    }

    #[test]
    fn only_our_own_older_copy_is_replaced() {
        let file = |build: &str, variable: &str| {
            let name = variable.encode_utf16().flat_map(u16::to_le_bytes);
            [b"MZ", build.as_bytes()]
                .concat()
                .into_iter()
                .chain(name)
                .collect::<Vec<u8>>()
        };
        let mark = |build: &str| {
            let mut mark = [0; 64];
            mark[0] = 1;
            mark[8..8 + build.len()].copy_from_slice(build.as_bytes());
            mark
        };
        let old = file("1234567 2026-12-31", "WindowsOnBtrfsLoader");
        let new = file("89abcde 2027-01-02", "WindowsOnBtrfsLoader");
        let started = mark("89abcde 2027-01-02");
        assert!(is_old_copy(&old, &new, &started));
        assert!(!is_old_copy(&new, &new, &started));
        assert!(!is_old_copy(b"MZ of Microsoft or Linux", &new, &started));
        // v0.1.0 leaves no mark, so it may have started this Windows itself.
        let first = file("0123456 2026-12-30", "WindowsOnBtrfsVolume");
        assert!(!is_old_copy(&first, &new, &started));
        // The new loader has not started Windows yet, or the loader that did says nothing about itself.
        assert!(!is_old_copy(&old, &new, &mark("1234567 2026-12-31")));
        assert!(!is_old_copy(&old, &new, &mark("")) && !is_old_copy(&old, &new, &[]));
    }

    fn part(kind: [u8; 16], head: usize, entries: &[&[u8]]) -> Vec<u8> {
        let each = 16 + entries[0].len();
        let size = 28 + head + each * entries.len();
        let mut out = kind.to_vec();
        for n in [size, head, each] {
            out.extend((n as u32).to_le_bytes());
        }
        out.resize(28 + head, 0);
        for entry in entries {
            out.extend([7; 16]);
            out.extend(*entry);
        }
        out
    }

    #[test]
    fn finds_each_certificate_and_no_checksum() {
        let list = [
            part([1; 16], 0, &[&[9; 32], &[8; 32]]),
            part(X509, 0, &[b"microsoft"]),
            part(X509, 4, &[b"mine", b"your"]),
        ]
        .concat();
        assert_eq!(certificates(&list), [&b"microsoft"[..], b"mine", b"your"]);
        assert!(certificates(&[]).is_empty());
    }

    #[test]
    fn only_a_new_loader_counts() {
        let mut mark = [0u8; 64];
        (mark[0], mark[4]) = (1, 3);
        assert!(loader_can(&mark, 1) && loader_can(&mark, 2) && !loader_can(&mark, 4));
        assert!(!loader_can(&mark[..63], 2) && !loader_can(&[], 2));
        mark[4] = 1; // the loader of version 0.3.0
        assert!(!loader_can(&mark, 2));
        (mark[0], mark[4]) = (2, 3);
        assert!(!loader_can(&mark, 2));
    }

    #[test]
    fn a_policy_gets_its_head() {
        let made = in_octets(&[7; 2900]).unwrap();
        assert_eq!((&made[..5], made.len()), (&[4, 0x82, 11, 84, 7][..], 2904));
        assert!(in_octets(&[7; 255]).is_none() && in_octets(&[7; 65536]).is_none());
    }

    #[test]
    fn a_damaged_list_ends_early() {
        let good = part(X509, 0, &[b"mine"]);
        for (at, wrong) in [
            (16, 0u32),
            (16, 27),
            (16, 9999),
            (20, u32::MAX),
            (24, 0),
            (24, 16),
        ] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&wrong.to_le_bytes());
            assert_eq!(
                certificates(&[good.clone(), bad].concat()),
                [b"mine"],
                "{at} {wrong}"
            );
        }
        for size in 0..good.len() {
            assert!(certificates(&good[..size]).is_empty());
        }
    }
}
