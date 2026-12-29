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
setgid). The driver also remembers the owner, group and mode for 15 seconds after a delete or a rename, for programs
that remove the old file first.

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
