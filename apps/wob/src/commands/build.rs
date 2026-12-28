use anyhow::Result;

use crate::{cli::Part, project::Project, runner::Script, ui::Ui};

pub fn run(project: &Project, ui: &dyn Ui, part: Part) -> Result<bool> {
    let (task, script, args): (_, _, &[&str]) = match part {
        Part::Driver => ("build driver", "system/driver/build.sh", &[]),
        Part::Bootloader => ("build bootloader", "system/bootloader/build.sh", &["pr144"]),
        Part::Converter => ("build converter", "tools/converter/build.sh", &[]),
        Part::Installer => ("build installer", "apps/installer/build.sh", &[]),
    };
    let args = args.iter().map(ToString::to_string).collect();
    Script::new(task, project.root.join(script), args).run(project, ui)
}
