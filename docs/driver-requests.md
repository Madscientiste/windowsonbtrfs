# Requests that the driver accepts

Programs talk to the btrfs driver with requests. Each request has a code, and the code says how its buffers reach
the driver:

- **Buffered:** Windows copies the program's buffers into the kernel. The driver reads and writes the copy.
- **Direct:** the output buffer is locked and mapped for the driver. The program can still change it while the
  driver works, so the driver builds each answer in its own memory and copies it out once.
- **Neither:** the driver gets the program's own pointers. It must check them and guard each access.

Windows itself checks the access that a code asks for, such as "read", against the handle. The driver checks the
rest. Kernel callers, such as WSL 1, skip the checks that only protect against programs.

**Example:** a normal user sends FSCTL_QUERY_ALLOCATED_RANGES with an output pointer of `0xFFFF800000001000`, a
kernel address. The driver gets "access violation" (`0xC0000005`) from its check and returns it. Windows keeps
running.

The test `tests/driver-requests` sends the dangerous cases as a normal user.

## Who is who

- **Anyone:** any user who has a handle of the right kind.
- **Root:** a program that runs as administrator, or with SeRestorePrivilege switched on. It stands for root of
  Linux, see [permissions.md](permissions.md).
- **Identification token:** Windows gives any program a token that only names another account, without its
  password (an "S4U" logon). A thread that uses such a token counts as nobody: see "Borrowed identities" below.
- **Owner:** the caller's linked Linux user owns the file, or the caller owns its Windows permissions.
- **Manage:** SeManageVolumePrivilege, which administrators have.
- **Volume handle:** a handle on the volume itself, such as `\\.\C:`. It has no file, so file requests refuse it.
- **Placeholder:** the empty folder that stands for a subvolume inside a snapshot. One object of the driver stands
  for all of them, so requests that change a file refuse it. It may still be read, moved or deleted.
- **Control device:** `\\.\Btrfs`. Anybody may open it. It mounts volumes and lists them, and refuses volume
  requests.

## File system requests (FSCTL)

| Code | Method | Who may use it | Checks |
| --- | --- | --- | --- |
| LOCK_VOLUME, DISMOUNT_VOLUME | Buffered | Volume handle with write access, or Manage, or an administrator, as in FAT | Not the boot volume or one with a page file, for a dismount |
| UNLOCK_VOLUME | Buffered | The handle that locked | |
| IS_VOLUME_MOUNTED, IS_VOLUME_DIRTY, QUERY_PERSISTENT_VOLUME_STATE | Buffered | Anyone | Length |
| FILESYSTEM_GET_STATISTICS | Buffered | Anyone | Length |
| ALLOW_EXTENDED_DASD_IO | Buffered | Volume handle | |
| INVALIDATE_VOLUMES | Buffered | SeTcbPrivilege | Length, handle |
| QUERY_RETRIEVAL_POINTERS | Neither | Kernel only, for the hibernation file | Length |
| MARK_AS_SYSTEM_HIVE | Buffered | Anyone; it changes nothing | |
| GET_RETRIEVAL_POINTERS | Neither | Anyone, on a file | Pointers probed, copies in the kernel, answer zeroed first |
| QUERY_ALLOCATED_RANGES | Neither | Read access, on a file | Pointers probed, copies in the kernel |
| QUERY_FILE_REGIONS | Buffered | Anyone, on a file | Lengths, offsets |
| GET_OBJECT_ID, CREATE_OR_GET_OBJECT_ID | Buffered | Anyone, on a file | Length |
| GET/SET_COMPRESSION, GET/SET_INTEGRITY_INFORMATION | Buffered | Anyone | Length; they change nothing |
| SET_REPARSE_POINT | Buffered | Write access; a symbolic link also needs SeCreateSymbolicLinkPrivilege or SeRestorePrivilege switched on, or Developer Mode | Buffer checked by Windows; at most 16216 bytes, see "What a save can hold"; kept apart from the file's data, see "Reparse points" |
| GET_REPARSE_POINT | Buffered | Anyone, on a file | Length; a short buffer gets STATUS_BUFFER_OVERFLOW |
| DELETE_REPARSE_POINT | Buffered | Write attributes, on a file | Length; only a reparse point that is there (`0xC0000275`), of the tag given (`0xC0000277`), as on NTFS |
| SET_SPARSE | Buffered | Write attributes, on a file | Length. Inside a transaction, it and the other requests that change a file keep the old state only for a handle with write data or write attributes |
| SET_ZERO_DATA | Buffered | Write data, on a file | Offsets; it stops at the end of the file, as on NTFS |
| DUPLICATE_EXTENTS_TO_FILE | Buffered | Write access, and read access to the source | Same volume, aligned offsets; both files locked in one order |
| CHECK_FOR_SECTION | Buffered | Write data, on a file | |
| TXFS_QUERY_RM_INFORMATION, TXFS_MODIFY_RM | Buffered | Anyone | Length; they change nothing |
| Oplock requests | Buffered | Anyone, on a file or folder | Done by Windows |
| Any other code | | Nobody | Refused, mostly as STATUS_INVALID_DEVICE_REQUEST |

## Requests of btrfs (FSCTL_BTRFS_)

| Code | Method | Who may use it | Checks |
| --- | --- | --- | --- |
| GET_FILE_IDS | Direct | Anyone, on a file | Length |
| GET_INODE_INFO | Direct | Read attributes, on a file | Length |
| SET_INODE_INFO | Direct | Write attributes for flags and compression. The owner, group and mode need write attributes or WRITE_DAC, then follow the rules of chmod and chown, see [permissions.md](permissions.md). Root for immutable or append-only | Length; only the flags that Linux knows; the driver's own flags are kept |
| GET_XATTRS | Buffered | Read or write attributes, on a file | Length; `trusted.*` and `security.*` shown to Root only |
| SET_XATTR | Direct | Write attributes. Without Root: the names that stand for Windows data, `btrfs.compression`, and POSIX ACLs for the Owner or with WRITE_DAC | Name of 1 to 255 bytes, node size, POSIX ACL format; `trusted.txf.*` refused to all |
| MKNOD | Direct | Add a file to the folder; Root for a device; the right to make symbolic links for one; Manage to choose the inode | Lengths, the same name rules as a new file |
| CREATE_SUBVOL | Direct | Add a folder | Lengths, name |
| CREATE_SNAPSHOT | Direct | Add a folder, traverse the source, and Owner of the source | Lengths, name, same volume |
| GET_DEVICES, GET_USAGE, GET_UUID, QUERY_BALANCE | Direct | Anyone, on any handle of the volume | Lengths; they only report |
| START/PAUSE/RESUME/STOP_BALANCE, START/QUERY/PAUSE/RESUME/STOP_SCRUB | Direct | Manage | Lengths |
| ADD_DEVICE, REMOVE_DEVICE, RESIZE, RESET_STATS | Direct | Manage | Lengths |
| RECEIVED_SUBVOL, RESERVE_SUBVOL, FIND_SUBVOL, SEND_SUBVOL, READ_SEND_BUFFER | Direct or buffered | Manage | Lengths |
| SET_DEFAULT_SUBVOL | Buffered | Manage | |
| GET_CSUM_INFO | Buffered | Read or write data, on a file | Length; only the sectors of the file, not the space reserved past its end |

Every request "on a file" refuses a volume handle. The ones that change a file also refuse a placeholder.

## Device requests (IOCTL)

| Code | Where | Who may use it | Checks |
| --- | --- | --- | --- |
| QUERY_FILESYSTEMS | Control device | Anyone | Length |
| PROBE_VOLUME | Control device | Manage | Length |
| UNLOAD | Control device | SeLoadDriverPrivilege | |
| MOUNTDEV_QUERY_STABLE_GUID, DISK_IS_WRITABLE | Volume handle | Anyone | Length |
| Mount manager and disk codes | Btrfs volume device | Windows | Answered by the driver |
| Any other code | Volume handle | As the disk decides | Passed to the disk with the caller's mode |
| Any code | File or folder handle | Nobody | Refused as STATUS_INVALID_PARAMETER, as on NTFS |

Windows checks the access that a code asks for against the volume handle. A normal user opens `\\.\C:` only for
reading attributes, so a request that reads or writes the disk is refused there.

## Other requests

| Request | Who may use it | Checks |
| --- | --- | --- |
| Open an existing file | Windows and the file's rules check the access asked for | "Overwrite" also checks write data, and "supersede" delete, as on NTFS. The handle does not get these rights |
| Query file information | Windows checks the access of each class | The smallest length of each class, for drivers too |
| Set file information | Windows checks the access; never on a volume handle; a placeholder only moves or goes | Lengths. The directory and reparse attributes come from the driver only. A hard link of a file under Linux's rules needs write attributes. A stream can't be renamed to a name that the driver keeps for itself, such as `:DOSATTRIB`. A stream can become the data of an empty file (`::$DATA`), as on NTFS, but not of a file with a second name, one in a transaction, or one that keeps an old reparse point in its data |
| Query EA | Read or write EA | Length with additions only; buffer locked |
| Set EA | Write EA; `$LXUID`, `$LXGID` and `$LXMOD` follow the rules of SET_INODE_INFO | The list is copied once, then checked, then used. All EAs of a file together get about 16 KB, or STATUS_EA_TOO_LARGE |
| Query and set security | Windows checks READ_CONTROL, WRITE_DAC, WRITE_OWNER | Buffer guarded; never set on a volume handle or a placeholder; rules over about 16 KB get STATUS_INVALID_SECURITY_DESCR |
| Read | Windows checks read access | A program's buffer is locked before a read without the cache |
| Directory listing and change notes | List access, on a folder | Buffer locked, also for the list of reparse points that administrators may read |
| Query volume information | Anyone | Lengths |
| Set volume label | Volume handle opened for writing, as on NTFS | Label length within the buffer |
| Lock a byte range | A file handle | Refused on the control device and the volume |
| Plug and play, power | Windows only | |

## Reparse points

A reparse point is a tag and some data that Windows or a filter acts on. Symbolic links and the shortcuts of Store
apps are reparse points. The driver keeps it in the xattr `user.reparse`, for files as for folders. The file's own data stays
apart, as on NTFS, so writing the file can't change the reparse point.

Older versions kept the reparse point of a file as the file's data. Such a file still works. Its data is its reparse
point, so only a caller who may make symbolic links can open it for writing. A new reparse point on it moves to the
xattr. A stream can't become its data either (0xC0000022). Otherwise a normal user could empty the file, then make
a stream that holds a symbolic link its data.

NTFS takes reparse points of up to 16 KB. Here one must fit in a tree node as an xattr. On a disk of 16 KB nodes, the
size that mkfs.btrfs picks, that leaves 16216 bytes. A larger one gets STATUS_IO_REPARSE_DATA_INVALID
(0xC0000278). Keeping it as the file's data instead would tie it to the file's contents again, as above.

To start a Store app, Windows first opens its shortcut with a backslash after the name, such as `winget.exe\`. A
name that ends in a backslash must be a folder, so the driver answers "not a directory" (0xC0000103), as NTFS does.
Windows then starts the app package. A Linux symbolic link is the one exception, because its target can be a folder.

## Memory that a program can change

A program can change its own memory while the driver works on a request, from another thread. So the driver must not
read a value twice from there, nor read back what it wrote there. These are the places where a request meets such
memory, and what each does:

- **Answers built in place:** GET_USAGE, GET_DEVICES, QUERY_SCRUB and QUERY_FILESYSTEMS read back offsets and counts
  that they had written. A normal user could stop Windows with GET_USAGE. Every btrfs request with a direct output
  now builds its answer in the driver's memory, at most 1 MB, and copies it out once. GET_FILE_IDS, GET_INODE_INFO,
  GET_UUID, QUERY_BALANCE and READ_SEND_BUFFER only wrote, and go the same way.
- **Neither method:** GET_RETRIEVAL_POINTERS and QUERY_ALLOCATED_RANGES copy their input once, and write their
  answer with a guarded copy. QUERY_RETRIEVAL_POINTERS is for the kernel only.
- **Buffered and direct input:** the input of every other request is in a copy that Windows made, in the kernel.
  That covers SET_INODE_INFO, SET_XATTR, MKNOD, the subvolume, balance, scrub, device and send requests, and the
  reparse point requests.
- **Small answers:** IS_VOLUME_DIRTY and GET_COMPRESSION write one number and read nothing back.
- **Reads and writes of the volume:** `windows/volume.c` passes the caller's locked buffer to the disk and reads
  nothing from it.
- **The list of reparse points:** it was written into the program's buffer under the tree lock, without locking the
  buffer first. A bad buffer stopped Windows. The buffer is now locked first.

## Borrowed identities

A thread can use the token of another account. With an identification token it may only look at who that is, not act
as them. These are the places that look at the caller's token, and how each treats such a token:

- **SeAccessCheck and the privilege checks:** Windows refuses an identification token there itself. That covers
  every open, rename, hard link, deletion and privilege the driver checks.
- **The rules of Linux:** root, the owner of a file, and chmod or chown read the token's user and groups. They go
  through one check, and an identification token gets `STATUS_BAD_IMPERSONATION_LEVEL` (`0xC00000A5`).
- **New files whose owner comes from the token:** MKNOD, CREATE_SUBVOL and a folder made for a move between
  subvolumes go through the same check. Each looks at the token once, before its first change. A failure after
  that sets C: read-only, and a program can change its thread's token at any moment.
- **The list of reparse points:** it is for administrators, and an identification token never counts as one.
- **The group of a new file:** it comes from the process's own token, never from a borrowed one.
- **A file without stored rules:** it gets its rules from its folder when it loads. Their owner comes from whoever
  loads it first. That gives nobody a right.

## What a save can hold

The driver keeps changes in memory and writes them to the disk later, in a save. When a save fails, the driver
sets the volume read-only, to keep it sound. So a request must refuse at once what a save can't write. Otherwise a
normal user could make C: read-only for everybody.

The limit that matters is the tree node, 16 KB on most disks. A save writes each xattr as one item, and one item
must fit in one node. One check, `xattr_fits`, says whether a name and a value fit. Each way in asks it before it
changes anything.

**Example:** a normal user sets EAs of 30000 bytes on their own file. The answer is STATUS_EA_TOO_LARGE
(0xC0000050), and C: stays writable. With a 16 KB node, one EA named `BIGONE` may hold 16206 bytes.

What the fourth review checked, and what each does now:

- **Reparse points:** refused past 16216 bytes, for files and folders.
- **EAs:** refused past the same limit, from NtSetEaFile and from a new file's EAs.
- **Rules (security descriptors):** refused when set, and when a new file, folder, subvolume or device node would
  get them from its folder. Inherited rules can be a little larger than the folder's. For an administrator, the
  entry for CREATOR OWNER also becomes one for Administrators, 24 bytes more. A normal user's new folder did not grow
  in the test, because Windows merges that entry with the user's own.
- **SET_XATTR:** the same check, as before.
- **DOS attributes, compression, case sensitivity:** the driver writes these itself, at most a few bytes.
- **Streams:** their size and name were checked already, against the room left in the item.
- **Names and hard links:** a name has at most 255 bytes, as in Linux.
- **Snapshots and received subvolumes:** a snapshot copies items that fit already. A received subvolume arrives
  through SET_XATTR and MKNOD, which check.
- **Transactions:** the undo copies hold the same xattrs as the files, and the driver's notes are small.
- **A stream that becomes the file's data:** the save deleted the whole file, then failed. The inode is kept now.

Not covered: two xattrs or two names whose hashes are equal share one item. A program that picks such names can
still fill one item past a node. It needs many long names in one folder, or many streams of one file. Then the
save fails, or cuts the item short. The check only sees what is on the disk already, not changes still in memory.
