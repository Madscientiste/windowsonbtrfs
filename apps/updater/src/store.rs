//! Store apps that Windows marked as damaged. A driver from before December 30, 2026 could not keep the marks of Windows'
//! own check, so Windows refuses to start those apps: system/driver/store-apps.md.

use anyhow::{Result, ensure};

use crate::{event::Event, hypervisor::powershell, say};

const DAMAGED: &str = r#"Get-AppxPackage -AllUsers | Where-Object { "$($_.Status)" -match 'Modified|NeedsRemediation' } | ForEach-Object Name"#;

fn damaged() -> Result<Vec<String>> {
    Ok(powershell(DAMAGED)?.lines().map(str::to_owned).collect())
}

pub fn look() -> Result<Event> {
    let damaged = damaged()?.len();
    Ok(Event::StoreApps { damaged })
}

pub fn repair() -> Result<Event> {
    powershell(include_str!("repair-store-apps.ps1"))?;
    let left = damaged()?;
    let event = Event::StoreApps {
        damaged: left.len(),
    };
    if !left.is_empty() {
        say(&event);
    }
    ensure!(
        left.is_empty(),
        "The files of these apps changed, so install them again from the Store: {}",
        left.join(", ")
    );
    Ok(event)
}
