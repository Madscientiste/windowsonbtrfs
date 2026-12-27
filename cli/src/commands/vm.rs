use anyhow::Result;

use crate::{cli::VmAction, event::Event, project::Project, ui::Ui};

pub fn run(project: &Project, ui: &dyn Ui, action: &VmAction) -> Result<bool> {
    match action {
        VmAction::List => {
            for (name, windows) in project.vms()? {
                ui.emit(&Event::Item {
                    kind: "vm",
                    name: &name,
                    summary: &windows,
                });
            }
        }
    }
    Ok(true)
}
