//! Which tests the changes of the user need.

use std::collections::BTreeSet;

use anyhow::Result;

use crate::{
    cli::TestArgs,
    commands::test::list,
    covers::Covers,
    event::Event,
    project::{Layer, Project, Test},
    source::Source,
    ui::Ui,
};

/// The tests that the changes need.
pub struct Picked {
    pub tests: Vec<Test>,
    /// The ones that can't run like this, and why.
    pub left_out: Vec<(String, String)>,
    /// Whether a file changed.
    pub changes: bool,
}

/// The tests that the changes can break. It says for each file which ones and why, and which tests it leaves out.
pub fn changed(project: &Project, ui: &dyn Ui, all: Vec<Test>, args: &TestArgs) -> Result<Picked> {
    let covers = Covers::read(project)?;
    let old = Source::before(&project.root)?;
    let files = Source::now(&project.root)?.changed_since(&project.root, &old)?;
    ui.emit(&Event::Group {
        name: "changed",
        summary: &format!("files since {}, and the tests they need", old.name),
    });
    let mut picked = BTreeSet::new();
    for file in &files {
        let pick = covers.pick(file, &all)?;
        ui.emit(&Event::Item {
            kind: "file",
            name: file,
            summary: &pick.why,
        });
        picked.extend(pick.tests);
    }
    let mut tests = Vec::new();
    let mut left_out = Vec::new();
    for test in all.into_iter().filter(|test| picked.contains(&test.name)) {
        let needs = test.about.needs.as_ref();
        let needs = needs.map(|needs| format!("it needs {needs}"));
        let reason = if let Some(needs) = &needs {
            needs
        } else if test.about.layer == Layer::Speed {
            "a benchmark runs alone. Run it by its name"
        } else if !args.layer.is_empty() && !args.layer.contains(&test.about.layer) {
            "its layer is not in --layer"
        } else {
            tests.push(test);
            continue;
        };
        ui.emit(&Event::Skipped {
            task: &test.name,
            reason,
        });
        left_out.push((test.name, reason.to_owned()));
    }
    Ok(Picked {
        tests,
        left_out,
        changes: !files.is_empty(),
    })
}

/// Says what would run, or why nothing did. Returns whether that is fine.
pub fn tell_picked(ui: &dyn Ui, picked: &Picked, dry_run: bool) -> bool {
    let needs_none = picked.changes && picked.left_out.is_empty();
    let ok = dry_run || needs_none;
    if picked.tests.is_empty() {
        let message = match picked.left_out.len() {
            0 if needs_none => "these changes need no test".into(),
            0 => "nothing changed, so no test ran".into(),
            1 => "nothing ran, 1 test skipped".into(),
            skipped => format!("nothing ran, {skipped} tests skipped"),
        };
        ui.emit(&Event::Summary {
            ok,
            message: &message,
        });
    }
    list(ui, &picked.tests);
    ok
}
