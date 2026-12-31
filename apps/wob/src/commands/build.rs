use anyhow::Result;

use crate::{
    cli::{self, Part},
    project::Project,
    runner::Script,
    ui::Ui,
};

pub fn run(project: &Project, ui: &dyn Ui, part: Part) -> Result<bool> {
    let (name, script, args): (_, _, &[&str]) = match part {
        Part::Driver => ("driver", "system/driver/build.sh", &[]),
        Part::Bootloader => ("bootloader", "system/bootloader/build.sh", &[]),
        Part::Converter => ("converter", "tools/converter/build.sh", &[]),
        Part::Installer => ("installer", "apps/installer/build.sh", &[]),
        Part::Manager => ("manager", "apps/manager/build-all.sh", &[]),
    };
    let args = args.iter().map(ToString::to_string).collect();
    let mut script = Script::new(format!("build {name}"), project.root.join(script), args);
    script.rerun = Some(cli::rerun(&["build", name], &[], true));
    script.run(project, ui)
}
