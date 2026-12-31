# Permissions of files that Windows and Linux share

A file on btrfs can have two sets of permissions, in two places:

- **Linux:** an owner, a group and a mode, such as `640`. Every file has them.
- **Windows:** a list of who may do what. A file has one when Windows made the file, or when somebody changed its
  permissions in Windows. The driver keeps it in an extended attribute, `security.NTACL`.

Each system uses its own set. A change in one does not change the other.

## A file without Windows permissions

Linux made it, so its Linux permissions decide in Windows too:

- **The owner** gets what the first digit of the mode gives.
- **The group and the others** get what their digit gives, and never more than the folder gives them. So a group that
  may write in Linux can still be refused in Windows.
- **A private folder** protects everything in it, as in Linux. This also holds for a file that anybody could read by
  its own mode, and for a program that opens a file by its number.
- **Administrators and Windows itself** are like Linux's root: the mode does not stop them. As always in Windows, a
  program only has those rights after "Run as administrator".
- **A change on a folder:** when somebody changes a folder's permissions in Windows, the Linux files in it still
  follow their own mode.
- **Programs:** Windows has no `x` on a file. Whoever may read a file may run it.
- **A folder** needs `x` as well as `w` before somebody adds or removes a name in it, as in Linux.
- **A sticky folder,** such as `/tmp` with mode `1777`: anybody may add a file. Only the file's owner and the
  folder's owner delete or move it.
- **A new name for a file** (a hard link) needs the right to change the file's attributes, which its owner and its
  writers have. Its rights come from its folder too, so a link into an open folder would give more. NTFS asks for
  nothing here, because there the folder never counts.

**Example:** `/home/ada` has mode `700`. In Windows, the account linked to `ada` opens her files. Another account gets
"Access is denied", also with the full path of a file.

## Linked accounts

Windows and Linux know people by different numbers. A link says that they are the same person. The installer links the
first account that signs in to user 1000, the first user of a Linux. Its new files then belong to that user in Linux.

To change the link or to add one, set a number (`DWORD`) with this name and value:

- **Key:** `HKLM\SYSTEM\CurrentControlSet\Services\btrfs\Mappings`
- **Name:** the account's SID, from `whoami /user`
- **Value:** the user's number, from `id -u` in Linux

`GroupMappings` does the same for groups. At first it links Windows' group Users to group 100, `users` in most Linux
systems. A new link counts for the files that nobody has opened yet. After a restart it counts for all of them.

## When a program saves a file

Many programs write a new file, then put it in the place of the old one. The new file takes the Linux owner, group and
mode of the old one. It never takes the two bits that let a program run as its file's owner or group (setuid and
setgid). It takes an owner or a group only if the program could give it with `chown`, as below. So a file of root
that a normal user replaces gets that user, not root. The driver also remembers the owner, group and mode for 15 seconds after a delete or a rename, for programs
that remove the old file first.

## Who may change a Linux owner, group or mode

Windows programs can change them with requests of the driver, or with the attributes `$LXUID`, `$LXGID` and
`$LXMOD` that WSL uses. The driver follows the rules of Linux. Root of Linux is a program that runs as
administrator, or one with SeRestorePrivilege switched on. So root in WSL 2 makes files of uid 0 when an
administrator started WSL. WSL 1 runs in the kernel and keeps its own rules.

- **The mode:** the file's owner may change it, as with `chmod`, on a handle with write attributes. A handle with
  WRITE_DAC may too.
- **The owner:** only root gives a file to another user. Anybody else may only keep it or take the user that
  their own account is linked to.
- **The group:** one of the caller's own groups, from `GroupMappings`, or the group with the number of its user.
  Most Linux systems give each user such a group.
- **setuid and setgid:** only for the caller's own user and groups, unless the caller is root.
- **Devices, and the attributes `security.*` and `trusted.*`:** only root makes them. Other users don't see these
  attributes. POSIX ACLs (`system.posix_acl_*`) are for the file's owner, as in Linux.
- **A snapshot:** only the owner of the subvolume, or root, takes one, as in Linux. A snapshot copies every file,
  with the rights it has now. `wob-snapshot.exe` runs as administrator for this. Only administrators can change the folder
  that holds the snapshots.
- **A borrowed identity:** Windows lets any program get a token that only names another account, without its
  password. With such a token, the caller is nobody: the driver answers `0xC00000A5` ("bad impersonation level").
- **Refused:** the driver answers "Access is denied". It never pretends that the change worked.

**Example:** the account linked to user 1000 may set mode `600` on its own file. It may not give that file to user 0
(root): the driver answers "Access is denied", and the owner stays 1000.

## Limits

- **`chmod` in Linux on a file with Windows permissions:** Windows keeps its own list. A `chmod 600` closes the file in
  Linux only.
- **Names in a private folder:** another account can't list them. If it already knows the full path of a file, it can
  still see that the file exists, with its size and dates.
- **A file with two names** (a hard link) in two folders follows the folder through which it was opened first.
- **A folder that Windows made** keeps its own list when you move it into a private Linux folder. Files from Linux
  below it then follow that list.
- **A copy is a new file:** it gets the rights of its new folder.
- **`cp -p` and `mv` in Linux** can make a new file, which has no Windows permissions any more.
- **Files of the group Administrators** have no user in Linux, so they belong to `nobody` (65534).
- **`chown` in WSL 2:** WSL 2 reaches a Windows disk through a program that runs as the Windows account of its user.
  So a `sudo chown` to another user is refused, like any program of that account. An account with no link can't
  make files with WSL's `metadata` option either: WSL gives them its own user, who is not linked to the account.
  Link the account to fix that.
- **Not proven:** WSL 2 was not tried with these rules. That it runs as the user's account, and that its `chmod`
  comes from the file's owner, are guesses from Microsoft's public pages.
