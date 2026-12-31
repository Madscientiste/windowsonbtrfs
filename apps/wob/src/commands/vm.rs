use anyhow::Result;

use crate::{
    cli::VmAction,
    event::Event,
    project::{DEFAULT_VM, Project},
    ui::Ui,
};

pub fn run(project: &Project, ui: &dyn Ui, action: &VmAction) -> Result<bool> {
    match action {
        VmAction::List => {
            let vms = project.vms()?;
            let summary = match vms.len() {
                0 => "none ready yet".to_owned(),
                1 => "1 ready in .lab/vms".to_owned(),
                n => format!("{n} ready in .lab/vms"),
            };
            ui.emit(&Event::Group {
                name: "VMs",
                summary: &summary,
            });
            for (name, windows) in &vms {
                ui.emit(&Event::Item {
                    kind: "vm",
                    name,
                    summary: windows,
                });
            }
            let next = if vms.is_empty() {
                "tools/lab/fetch-windows.sh 11".to_owned()
            } else {
                let pick = vms
                    .iter()
                    .find(|(name, _)| name == DEFAULT_VM)
                    .map_or(vms[0].0.as_str(), |(name, _)| name.as_str());
                format!("tools/wob test boot --vm {pick}")
            };
            ui.emit(&Event::Hint { text: &next });
        }
    }
    Ok(true)
}
