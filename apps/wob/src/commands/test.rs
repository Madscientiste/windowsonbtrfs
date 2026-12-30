use std::fs::File;

use anyhow::{Result, bail};
use clap::ValueEnum;

use crate::{
    builds,
    cli::{self, TestArgs},
    event::Event,
    lanes::Lane,
    project::{DEFAULT_VM, Layer, Project, Test},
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
            test.check_extra(&args.extra)?;
            if args.mine && !test.uses_vm() {
                bail!("{name} takes no VM, so --mine would change nothing");
            }
            let (vm, _lock) = choose_vm(project, ui, args)?;
            run_one(project, ui, test, &vm, args)
        }
        (None, Some(layer)) => {
            let (vm, _lock) = choose_vm(project, ui, args)?;
            run_layer(project, ui, &tests, layer, &vm, args)
        }
        (None, None) => {
            list(ui, &tests);
            Ok(true)
        }
    }
}

/// The VM of the tests, and the lock that keeps it.
fn choose_vm(project: &Project, ui: &dyn Ui, args: &TestArgs) -> Result<(String, File)> {
    if args.mine {
        return builds::mine(project, ui, &args.vm);
    }
    Ok((args.vm.clone(), builds::keep(project, &args.vm)?))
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
    vm: &str,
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
        } else if run_one(project, ui, test, vm, args)? {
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

fn run_one(project: &Project, ui: &dyn Ui, test: &Test, vm: &str, args: &TestArgs) -> Result<bool> {
    if test.uses_vm() {
        project.check_vm(vm)?;
    }
    // The quick tests start no VM.
    let _lane = match test.about.layer {
        Layer::Quick => None,
        _ => Some(Lane::wait(project, ui)?),
    };
    let mut cmd = script(project, test, vm, &args.extra)?;
    cmd.rerun = Some(rerun_command(&test.name, args));
    cmd.show_output = test.about.layer == Layer::Speed;
    cmd.run(project, ui)
}

fn rerun_command(name: &str, args: &TestArgs) -> String {
    let mut sub = vec!["test", name];
    if args.vm != DEFAULT_VM {
        sub.extend(["--vm", args.vm.as_str()]);
    }
    if args.mine {
        sub.push("--mine");
    }
    cli::rerun(&sub, &args.extra, false)
}

pub fn script(project: &Project, test: &Test, vm: &str, extra: &[String]) -> Result<Script> {
    let (script, mut args) = match test.own_script() {
        Some(script) => (script, fill_in(&test.about.args, vm)),
        None => {
            let job = test.dir.join("job").to_string_lossy().into_owned();
            (
                project.root.join("tools/lab/vm.sh"),
                vec!["run".into(), vm.into(), job],
            )
        }
    };
    args.extend_from_slice(extra);
    let mut script = Script::new(format!("test {}", test.name), script, args);
    if test.own_script().is_none() {
        // Those checks are about btrfs.
        let on_btrfs = project
            .lab
            .join("vms")
            .join(vm)
            .join("freeldr.ini")
            .is_file();
        let known = if on_btrfs {
            test.known(&project.root)?
        } else {
            Vec::new()
        };
        script.only_job = Some(known);
    }
    Ok(script)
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
