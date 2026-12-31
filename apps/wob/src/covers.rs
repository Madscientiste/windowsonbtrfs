//! Which tests run after a change, from `tests/covers.toml`. A file it does not know runs too much, never too little.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::Deserialize;

use crate::project::{Layer, Project, Test};

const FILE: &str = "tests/covers.toml";

/// A test in one of these lists can also be the name of a layer.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Covers {
    whole: Vec<String>,
    nothing: Vec<String>,
    unsure: Vec<String>,
    core: Core,
    tests: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Core {
    tests: Vec<String>,
    files: Vec<String>,
}

/// The tests of one changed file, and why.
pub struct Pick {
    pub tests: BTreeSet<String>,
    pub why: String,
}

impl Covers {
    pub fn read(project: &Project) -> Result<Self> {
        let text = fs::read_to_string(project.root.join(FILE))
            .with_context(|| format!("can't read {FILE}"))?;
        toml::from_str(&text).with_context(|| format!("can't read {FILE}"))
    }

    pub fn pick(&self, file: &str, all: &[Test]) -> Result<Pick> {
        let lines = self.tests.iter().filter(|(path, _)| matches(path, file));
        let lines: Vec<_> = lines.flat_map(|(_, tests)| tests).collect();
        // A page can have a line too, when a test names it.
        if lines.is_empty() && any(&self.nothing, file) {
            return Ok(Pick {
                tests: BTreeSet::new(),
                why: "no test reads it".into(),
            });
        }
        let own = all.iter().map(|test| &test.name);
        let mut names: Vec<_> = own
            .filter(|name| file.starts_with(&format!("tests/{name}/")))
            .collect();
        names.extend(lines);
        let core = any(&self.core.files, file);
        if core {
            names.extend(&self.core.tests);
        }
        let known = !names.is_empty() && !any(&self.unsure, file);
        if !known {
            names.extend(&self.whole);
        }
        let mut tests = expand(&names, all)?;
        let list = || tests.iter().cloned().collect::<Vec<_>>().join(", ");
        let why = match (known, core) {
            (false, _) => format!(
                "no sure line in {FILE}, so all of {}",
                self.whole.join(", ")
            ),
            (_, true) => format!("everything goes through it: {}", list()),
            _ => list(),
        };
        // They take seconds, and need no line.
        let quick = all.iter().filter(|test| test.about.layer == Layer::Quick);
        tests.extend(quick.map(|test| test.name.clone()));
        Ok(Pick { tests, why })
    }
}

fn any(paths: &[String], file: &str) -> bool {
    paths.iter().any(|path| matches(path, file))
}

fn matches(path: &str, file: &str) -> bool {
    match path.strip_prefix('*') {
        Some(end) => file.ends_with(end),
        None => file == path || path.ends_with('/') && file.starts_with(path),
    }
}

fn expand(names: &[&String], all: &[Test]) -> Result<BTreeSet<String>> {
    let mut tests = BTreeSet::new();
    for name in names {
        let layer = Layer::from_str(name, false).ok();
        let mut found = all
            .iter()
            .filter(|test| test.name == **name || Some(test.about.layer) == layer)
            .peekable();
        if found.peek().is_none() {
            bail!("{FILE} names {name}, and there is no such test");
        }
        tests.extend(found.map(|test| test.name.clone()));
    }
    Ok(tests)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// Without the quick tests.
    fn names<'a>(pick: &Pick, all: &'a [Test]) -> Vec<&'a str> {
        let slow = all.iter().filter(|test| test.about.layer != Layer::Quick);
        let picked = slow.filter(|test| pick.tests.contains(&test.name));
        picked.map(|test| test.name.as_str()).collect()
    }

    #[test]
    fn the_list_fits_the_files_and_tests_of_the_project() {
        let project = Project::find().unwrap();
        let all = project.tests().unwrap();
        let covers = Covers::read(&project).unwrap();
        let paths = covers.tests.keys().chain(&covers.core.files);
        let unsure = covers.unsure.iter().filter(|path| !path.starts_with('*'));
        for path in paths.chain(unsure) {
            assert!(project.root.join(path).exists(), "{path} is gone");
            covers.pick(path, &all).unwrap();
        }
        let lines = covers.tests.values().flatten();
        let named: BTreeSet<_> = lines.chain(&covers.core.tests).collect();
        let slow = |test: &&Test| [Layer::Features, Layer::Damage].contains(&test.about.layer);
        for test in all.iter().filter(slow) {
            // This one tests Linux, and none of the files here.
            let known = named.contains(&test.name) || test.name == "linux-hibernate";
            assert!(known, "{FILE} has no line with {}", test.name);
        }
    }

    #[test]
    fn a_file_without_a_sure_line_runs_everything() {
        let project = Project::find().unwrap();
        let all = project.tests().unwrap();
        let mut covers = Covers::read(&project).unwrap();
        let whole = |pick: &Pick| {
            let wanted = |test: &&Test| {
                [Layer::Quick, Layer::Features, Layer::Damage].contains(&test.about.layer)
            };
            all.iter()
                .filter(wanted)
                .all(|test| pick.tests.contains(&test.name))
        };
        // A line for a header changes nothing.
        let line = ("system/driver/src/files/txf.h".into(), vec!["boot".into()]);
        covers.tests.extend([line]);
        for file in ["new.c", "btrfs_drv.h", "files/txf.h"] {
            let file = format!("system/driver/src/{file}");
            let pick = covers.pick(&file, &all).unwrap();
            assert!(
                whole(&pick) && pick.why.starts_with("no sure line"),
                "{file}"
            );
        }

        let known = "tools/lab/secure-boot.sh";
        assert_eq!(
            names(&covers.pick(known, &all).unwrap(), &all),
            ["secure-boot"]
        );
        covers.unsure.push(known.into());
        assert!(whole(&covers.pick(known, &all).unwrap()));
    }

    #[test]
    fn a_change_in_a_test_runs_that_test_and_text_runs_none() {
        let project = Project::find().unwrap();
        let all = project.tests().unwrap();
        let covers = Covers::read(&project).unwrap();
        let own = covers.pick("tests/boot/job/run.ps1", &all).unwrap();
        assert_eq!(names(&own, &all), ["boot"]);
        assert!(own.tests.contains("unit"), "the quick tests always run");
        let shared = covers.pick("tests/data-drive/verify.sh", &all).unwrap();
        assert_eq!(names(&shared, &all), ["data-drive", "shared-drive"]);
        assert!(covers.pick("docs/new.md", &all).unwrap().tests.is_empty());
        let core = covers.pick("system/driver/src/files/read.c", &all).unwrap();
        assert!(core.tests.contains("power-cut") && core.tests.contains("growing-file"));
        assert!(!core.tests.contains("wsl"));
    }

    /// The files and folders of the project that this line of a script names.
    fn named(root: &Path, line: &str) -> Vec<String> {
        let part = |c: char| c.is_alphanumeric() || "./_-".contains(c);
        let mut found = Vec::new();
        for word in line.split(|c| !part(c)).filter(|word| word.contains('/')) {
            // "$ROOT/tools/x.sh" and "$HERE/../boot/x.sh".
            let end = word.rsplit_once("../").map(|(_, end)| end);
            let after = word.split_once('/').map(|(_, end)| end.to_owned());
            let beside = end.map(|end| format!("tests/{end}"));
            let paths = [Some(word.to_owned()), after, end.map(Into::into), beside];
            for path in paths.into_iter().flatten() {
                let path = path.trim_end_matches(['/', '.']);
                if root.join(path).is_file() {
                    found.push(path.to_owned());
                } else if path.starts_with("tests/") && root.join(path).is_dir() {
                    found.extend(files(&root.join(path)).iter().map(|file| {
                        let file = file.strip_prefix(root).unwrap();
                        file.to_string_lossy().into_owned()
                    }));
                }
            }
        }
        found
    }

    fn files(dir: &Path) -> Vec<PathBuf> {
        let paths = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        let inside = |path: PathBuf| {
            if path.is_dir() {
                files(&path)
            } else {
                vec![path]
            }
        };
        paths.flat_map(inside).collect()
    }

    #[test]
    fn a_test_runs_when_a_file_that_it_names_changes() {
        let project = Project::find().unwrap();
        let all = project.tests().unwrap();
        let covers = Covers::read(&project).unwrap();
        let mut missing = BTreeSet::new();
        for test in all.iter().filter(|test| test.about.layer != Layer::Speed) {
            for page in test.about.known.iter().map(|known| &known.page) {
                let pick = covers.pick(page, &all).unwrap();
                assert!(pick.tests.contains("unit"), "{page} can go in silence");
            }
            let texts = files(&test.dir)
                .into_iter()
                .filter_map(|file| fs::read_to_string(file).ok());
            let texts = texts.collect::<Vec<_>>().join("\n");
            let lines = texts
                .lines()
                .filter(|line| !line.trim_start().starts_with('#'));
            for file in lines.flat_map(|line| named(&project.root, line)) {
                let pick = covers.pick(&file, &all).unwrap();
                // Without a line it runs three whole layers, and says so.
                let sure = !file.ends_with(".md") && !pick.why.starts_with("no sure line");
                if sure && !pick.tests.contains(&test.name) {
                    missing.insert(format!("{file}: {}", test.name));
                }
            }
        }
        assert!(missing.is_empty(), "{FILE} misses {missing:#?}");
    }
}
