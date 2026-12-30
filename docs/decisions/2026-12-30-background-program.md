# One small background program, in `apps/helper`

Approved by Shaade on 30 December 2026.

## The problem

Three wishes need a program that runs while you use Windows. It warns when `C:` becomes read-only, takes snapshots by
itself, and updates our driver. A driver can't show a message. A snapshot needs administrator rights, but a message
must appear in the session of a normal user.

## The options

- **Three programs:** each is simple, but they repeat the talk with the driver and the settings.
- **A Windows service and a separate window program:** the usual way, with two programs to install, sign and update.
- **One program file with two roles:** Windows' Task Scheduler starts it with rights for the work, and without for the
  messages.

## The choice

One Rust program with two roles. The **worker** takes and removes snapshots, checks the disks, and installs updates.
The **messenger** shows notifications and asks questions. The worker writes each event to a file, and the messenger
shows it.

- **The driver answers one new question,** "how are you?", with its state, the reason and the error counts.
- **Before a new driver, the worker takes a snapshot.** Without one, it stops. This must exist before the new engine
  reaches the laptop, at least as a script.
- **`apps/recovery` becomes a command of this program.**
- **Not known yet:** how to notice a Windows update before it starts. A test in a virtual machine must show it.
