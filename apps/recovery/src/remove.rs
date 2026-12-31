//! Deletes a snapshot. The driver only deletes one that is empty, so every file in it has to go first.

use std::{
    io::{self, ErrorKind},
    thread::sleep,
    time::{Duration, Instant},
    vec::IntoIter,
};

use anyhow::{Context, Result, bail, ensure};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ADD_FILE, FILE_LIST_DIRECTORY, FILE_WRITE_ATTRIBUTES, WRITE_DAC, WRITE_OWNER,
};

use crate::{
    node::{Entry, Node},
    rights::{self, Descriptor, ONLY_ADMINISTRATORS},
    rules::Snapshot,
};

/// A snapshot with this file in it, and without the kernel, is being deleted. The file goes last, so a power cut can't
/// leave a half snapshot that looks whole.
pub const MARK: &str = "deleted-by-wob-snapshot";

/// Without this file, the boot menu no longer offers the snapshot.
pub const KERNEL: &[&str] = &["Windows", "System32", "ntoskrnl.exe"];

/// The driver saves all deletions since the last save in one go, and Windows waits meanwhile.
const SAVE_AFTER: u64 = 2000;

/// A folder that is being read. The walks keep their own list of these: a user can make folders deeper than the stack.
struct Open {
    name: String,
    node: Node,
    left: IntoIter<Entry>,
}

impl Open {
    fn new(name: &str, node: Node) -> Result<Self> {
        let entries = match node.entries() {
            // A link made by Linux has no files of its own to read.
            Err(_) if node.is_link() => vec![],
            other => other.with_context(|| format!("read {name}"))?,
        };
        Ok(Self {
            name: name.to_owned(),
            node,
            left: entries.into_iter(),
        })
    }
}

fn place(folders: &[Open], name: &str) -> String {
    let names = folders.iter().map(|folder| folder.name.as_str());
    names.chain([name]).collect::<Vec<_>>().join(r"\")
}

pub fn remove(snapshot: &Snapshot, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let open = |access| -> Result<Node> {
        let node = Node::open(&snapshot.path, access).context("open the snapshot")?;
        // Someone can put another folder in its place after the list was made.
        ensure!(
            node.snapshot() == Some(snapshot.id),
            "the snapshot is not there any more"
        );
        Ok(node)
    };
    refuse_others_inside(Open::new(&snapshot.name, open(FILE_LIST_DIRECTORY)?)?)?;
    let look = open(FILE_WRITE_ATTRIBUTES)?;
    let was_read_only = look.is_read_only();
    if was_read_only {
        look.set_read_only(false)
            .context("make the snapshot writable")?;
    }
    let mut count = Count {
        files: 0,
        last: Instant::now(),
        progress,
    };
    let change = FILE_WRITE_ATTRIBUTES | FILE_ADD_FILE | WRITE_DAC | WRITE_OWNER;
    let top = open(DELETE | FILE_LIST_DIRECTORY | change)
        .and_then(|top| begin(&top, &mut count).map(|()| top));
    let top = match top {
        Err(error) if was_read_only => {
            look.set_read_only(true)
                .context("make the snapshot read-only again")?;
            return Err(error);
        }
        other => other?,
    };
    finish(&snapshot.name, top, &mut count)
        .context("the snapshot is only half deleted. Delete it again to finish")
}

/// The driver would delete a snapshot inside this one without a word, and it can hold files of someone.
fn refuse_others_inside(top: Open) -> Result<()> {
    let snapshot = top.node.ids.snapshot;
    let mut others = vec![];
    let mut folders = vec![top];
    while let Some(folder) = folders.last_mut() {
        let Some(entry) = folder.left.next() else {
            folders.pop();
            continue;
        };
        if !entry.can_hold_files() {
            continue;
        }
        let name = String::from_utf16_lossy(&entry.name);
        // The driver shows most snapshots inside a snapshot as an empty folder. But when it is the Windows that runs now,
        // opening that folder gives the real one.
        let node = if entry.is_snapshot() {
            None
        } else {
            match folder.node.child(&entry.name, FILE_LIST_DIRECTORY) {
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                other => Some(other.with_context(|| format!("open {name}"))?),
            }
        };
        match node {
            Some(node) if node.belongs_to(snapshot) => {
                if node.can_hold_files() {
                    folders.push(Open::new(&name, node)?);
                }
            }
            _ => others.push(place(&folders, &name)),
        }
    }
    if !others.is_empty() {
        bail!(
            "other subvolumes are inside this snapshot. Move or delete them first, or start another Windows if one of them runs now: {}",
            others.join(", ")
        );
    }
    Ok(())
}

fn is_mark(entry: &Entry) -> bool {
    String::from_utf16_lossy(&entry.name).eq_ignore_ascii_case(MARK)
}

/// Turns the snapshot into one that is half deleted. A power cut leaves both changes, or none.
fn begin(top: &Node, count: &mut Count) -> Result<()> {
    if top.find(&[MARK], 0)?.is_none() {
        // A folder or a link can have this name, also in the Windows that the snapshot is of.
        let mut entries = top.entries().context("read the snapshot")?;
        entries.retain(is_mark);
        for entry in entries {
            let Some(node) = open_to_delete(top, &entry)? else {
                continue;
            };
            let node = if node.can_hold_files() {
                empty(Open::new(MARK, node)?, count)?
            } else {
                node
            };
            node.delete().with_context(|| format!("delete {MARK}"))?;
        }
    }
    let mark = top.new_file(MARK, DELETE).context("mark the snapshot")?;
    let kernel = patiently(|| {
        top.find(KERNEL, DELETE | FILE_WRITE_ATTRIBUTES)?
            .map_or(Ok(()), |kernel| kernel.delete())
    });
    if kernel.is_err() {
        let _ = mark.delete();
    }
    kernel.context("delete the kernel of the snapshot")
}

fn finish(name: &str, top: Node, count: &mut Count) -> Result<()> {
    // What is left at the end keeps these rights, so nobody can put another Windows in it.
    rights::set(top.file(), &Descriptor::new(ONLY_ADMINISTRATORS)?).context("protect it")?;
    crate::windows::save()?;
    let mut entries = top.entries().context("read the snapshot")?;
    entries.retain(|entry| !is_mark(entry));
    let top = Open {
        name: name.to_owned(),
        node: top,
        left: entries.into_iter(),
    };
    let top = empty(top, count)?;
    if let Some(mark) = top.find(&[MARK], DELETE | FILE_WRITE_ATTRIBUTES)? {
        mark.delete().context("delete the mark")?;
    }
    // The driver keeps a hidden folder "$Txf" in every snapshot. It protects that folder from us, and then says that
    // the snapshot is not empty. What stays is an empty folder of a few KB, which no list shows.
    if let Err(error) = top.delete()
        && (error.kind() != ErrorKind::DirectoryNotEmpty || !top.entries()?.is_empty())
    {
        // Without the mark, no list would show what is left.
        top.new_file(MARK, 0).context("mark the snapshot again")?;
        return Err(error).context("delete the empty snapshot");
    }
    crate::windows::save()
}

struct Count<'a> {
    files: u64,
    last: Instant,
    progress: &'a mut dyn FnMut(u64),
}

impl Count<'_> {
    fn one(&mut self) -> Result<()> {
        self.files += 1;
        if self.files.is_multiple_of(SAVE_AFTER) {
            crate::windows::save()?;
        }
        if self.last.elapsed() > Duration::from_millis(500) {
            self.last = Instant::now();
            (self.progress)(self.files);
        }
        Ok(())
    }
}

/// Deletes all in this folder, and gives the folder back. The user of a file can swap it for a link at any moment, so
/// each one is opened in its own folder, checked, and deleted through that same handle.
fn empty(top: Open, count: &mut Count) -> Result<Node> {
    let snapshot = top.node.ids.snapshot;
    let mut folders = vec![];
    let mut folder = top;
    loop {
        let (node, name) = if let Some(entry) = folder.left.next() {
            let name = String::from_utf16_lossy(&entry.name);
            let opened = open_to_delete(&folder.node, &entry);
            let Some(node) = opened.with_context(|| format!("open {name}"))? else {
                continue;
            };
            ensure!(
                node.belongs_to(snapshot),
                "{name} moved to another subvolume"
            );
            if node.can_hold_files() {
                folders.push(folder);
                folder = Open::new(&name, node)?;
                continue;
            }
            (node, name)
        } else {
            let Some(parent) = folders.pop() else {
                return Ok(folder.node);
            };
            let done = std::mem::replace(&mut folder, parent);
            (done.node, done.name)
        };
        patiently(|| node.delete())
            .with_context(|| format!(r"delete {}\{name}", place(&folders, &folder.name)))?;
        count.one()?;
    }
}

/// Nothing when it is gone already.
fn open_to_delete(folder: &Node, entry: &Entry) -> io::Result<Option<Node>> {
    match patiently(|| folder.child(&entry.name, entry.delete_access())) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

/// An antivirus may look at a file right now.
fn patiently<T>(work: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match work() {
            Err(error) if error.kind() != ErrorKind::NotFound && tries < 10 => {
                tries += 1;
                sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}
