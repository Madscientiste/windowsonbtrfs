use anyhow::{Result, bail};
use clap::ValueEnum;

use crate::{
    cli::TestArgs,
    event::Event,
    lanes::Lane,
    project::{Layer, Project, Test},
    runner::Script,
    stop,
    ui::Ui,
};

pub fn run(project: &Project, ui: &dyn Ui, args: &TestArgs) -> Result<bool> {
    let tests = project.tests()?;
    match (&args.name, args.layer) {
        (Some(name), _) => {
            let Some(test) = tests.iter().find(|test| test.name == *name) else {
                bail!("there is no test named {name}. `wob test` lists them");
            };
            if let (Some(needs), true) = (&test.about.needs, args.extra.is_empty()) {
                bail!("this test needs {needs}: wob test {name} -- {needs}");
            }
            run_one(project, ui, test, args)
        }
        (None, Some(layer)) => run_layer(project, ui, &tests, layer, args),
        (None, None) => {
            list(ui, &tests);
            Ok(true)
        }
    }
}

fn list(ui: &dyn Ui, tests: &[Test]) {
    for layer in Layer::value_variants() {
        let about = layer.to_possible_value().expect("no layer is hidden");
        let summary = about
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default();
        ui.emit(&Event::Group {
            name: about.get_name(),
            summary: &summary,
        });
        for test in tests.iter().filter(|test| test.about.layer == *layer) {
            ui.emit(&Event::Item {
                kind: "test",
                name: &test.name,
                summary: &test.about.summary,
            });
        }
    }
}

fn run_layer(
    project: &Project,
    ui: &dyn Ui,
    tests: &[Test],
    layer: Layer,
    args: &TestArgs,
) -> Result<bool> {
    let mut passed = 0;
    let mut failed = Vec::new();
    for test in tests.iter().filter(|test| test.about.layer == layer) {
        if let Some(needs) = &test.about.needs {
            ui.emit(&Event::Skipped {
                task: &test.name,
                reason: &format!("it needs {needs}"),
            });
        } else if run_one(project, ui, test, args)? {
            passed += 1;
        } else {
            failed.push(test.name.as_str());
        }
        if stop::requested() {
            bail!("stopped");
        }
    }
    let message = match failed.as_slice() {
        [] => format!("{passed} passed"),
        names => format!(
            "{passed} passed, {} failed: {}",
            names.len(),
            names.join(", ")
        ),
    };
    ui.emit(&Event::Summary {
        ok: failed.is_empty(),
        message: &message,
    });
    Ok(failed.is_empty())
}

fn run_one(project: &Project, ui: &dyn Ui, test: &Test, args: &TestArgs) -> Result<bool> {
    let own_script = test.dir.join("test.sh");
    let has_script = own_script.is_file();
    if !has_script || test.about.args.iter().any(|arg| arg.contains("{vm}")) {
        project.check_vm(&args.vm)?;
    }
    let (script, mut script_args) = if has_script {
        (own_script, fill_in(&test.about.args, &args.vm))
    } else {
        let job = test.dir.join("job").to_string_lossy().into_owned();
        (
            project.root.join("tools/lab/vm.sh"),
            vec!["run".into(), args.vm.clone(), job],
        )
    };
    script_args.extend_from_slice(&args.extra);
    // The quick tests start no VM.
    let _lane = match test.about.layer {
        Layer::Quick => None,
        _ => Some(Lane::wait(project, ui)?),
    };
    Script::new(format!("test {}", test.name), script, script_args).run(project, ui)
}

fn fill_in(args: &[String], vm: &str) -> Vec<String> {
    args.iter().map(|arg| arg.replace("{vm}", vm)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_vm_goes_in_its_place() {
        let args = ["3".to_owned(), "win11".to_owned(), "{vm}".to_owned()];
        assert_eq!(super::fill_in(&args, "mine"), ["3", "win11", "mine"]);
    }
}
