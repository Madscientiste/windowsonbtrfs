use anyhow::Result;

use crate::{
    event::{Event, Status},
    host,
    project::Project,
    ui::Ui,
};

pub fn run(project: &Project, ui: &dyn Ui) -> Result<bool> {
    let mut failed = 0;
    for check in host::checks(project) {
        failed += usize::from(check.status == Status::Failed);
        ui.emit(&Event::Check(&check));
    }
    let message = match failed {
        0 => "This computer is ready".to_owned(),
        1 => "One thing to fix, then run setup again".to_owned(),
        _ => format!("{failed} things to fix, then run setup again"),
    };
    ui.emit(&Event::Summary {
        ok: failed == 0,
        message: &message,
    });
    let next = if failed == 0 {
        "cargo wob test --layer quick"
    } else {
        "cargo wob setup"
    };
    ui.emit(&Event::Hint { text: next });
    Ok(failed == 0)
}
