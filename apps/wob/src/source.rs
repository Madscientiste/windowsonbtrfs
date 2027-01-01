//! The source of a build: a Git tree, from a commit or from the files as they are now.

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};

pub struct Source {
    /// What a person sees, such as "656639f".
    pub name: String,
    tree: String,
}

impl Source {
    /// The last commit of `dev` that this branch has. Newer commits of `dev` are not part of the comparison.
    pub fn before(root: &Path) -> Result<Self> {
        let commit = git(root, &["merge-base", "HEAD", &dev(root, false)?])
            .context("can't find where this branch left dev. Get dev with: tools/dev.sh --fetch")?;
        Self::commit(root, &commit)
    }

    pub fn commit(root: &Path, commit: &str) -> Result<Self> {
        let hash = format!("{commit}^{{commit}}");
        let name = git(root, &["rev-parse", "--short", &hash])?;
        if git(root, &["merge-base", "--is-ancestor", &hash, "HEAD"]).is_err() {
            bail!("{name} is not in your branch, so more than your fix would differ");
        }
        let tree = git(root, &["rev-parse", &format!("{commit}^{{tree}}")])?;
        Ok(Self { name, tree })
    }

    /// The files of the checkout, those without a commit included. Git's own index stays as it is.
    pub fn now(root: &Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let index = dir.path().join("index");
        let run = |args: &[&str]| {
            let mut command = Command::new("git");
            command
                .current_dir(root)
                .args(args)
                .env("GIT_INDEX_FILE", &index);
            text(command)
        };
        run(&["read-tree", "HEAD"])?;
        run(&["add", "--all"])?;
        Ok(Self {
            name: "your files".into(),
            tree: run(&["write-tree"])?,
        })
    }

    /// The Git name of one folder or file. The same content always has the same name.
    pub fn id(&self, root: &Path, path: &str) -> Result<String> {
        git(root, &["rev-parse", &format!("{}:{path}", self.tree)])
    }

    /// The files that differ from `old`, those that are gone included.
    pub fn changed_since(&self, root: &Path, old: &Self) -> Result<Vec<String>> {
        let args = ["diff", "--name-only", "--no-renames", "-z"];
        let names = git(root, &[&args[..], &[&old.tree, &self.tree]].concat())?;
        let names = names.split('\0').filter(|name| !name.is_empty());
        Ok(names.map(str::to_owned).collect())
    }

    /// Copies the files to `dir`, so that a later edit changes nothing there.
    pub fn export(&self, root: &Path, dir: &Path) -> Result<()> {
        let mut archive = Command::new("git")
            .current_dir(root)
            .args(["archive", &self.tree])
            .stdout(Stdio::piped())
            .spawn()?;
        let files = archive.stdout.take().expect("it was just asked for");
        let unpacked = Command::new("tar")
            .arg("-xC")
            .arg(dir)
            .stdin(files)
            .status()?;
        if !archive.wait()?.success() || !unpacked.success() {
            bail!("can't copy the files of {}", self.name);
        }
        Ok(())
    }
}

/// The name of `dev` of the real project in this clone. `fetch` gets its newest commits first.
pub fn dev(root: &Path, fetch: bool) -> Result<String> {
    let mut command = Command::new(root.join("tools/dev.sh"));
    command.current_dir(root).args(fetch.then_some("--fetch"));
    text(command)
}

/// A short name for `text`: 8 characters that change when the text does.
pub fn short_hash(text: &str) -> Result<String> {
    let mut git = Command::new("git")
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    git.stdin
        .take()
        .expect("it was just asked for")
        .write_all(text.as_bytes())?;
    let hash = String::from_utf8(git.wait_with_output()?.stdout)?;
    Ok(hash.get(..8).context("git gave no hash")?.to_owned())
}

pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command.current_dir(root).args(args);
    text(command)
}

fn text(mut command: Command) -> Result<String> {
    let output = command.output().context("can't start git")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
