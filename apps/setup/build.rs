//! Puts the files of the folder WOB_PROGRAMS in the program.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo:rerun-if-env-changed=WOB_PROGRAMS");
    println!("cargo:rerun-if-env-changed=WOB_VERSION");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut list = String::new();
    if let Ok(folder) = env::var("WOB_PROGRAMS") {
        println!("cargo:rerun-if-changed={folder}");
        add(Path::new(&folder), "", &mut list);
    }
    fs::write(out.join("files.rs"), format!("&[{list}]")).unwrap();
}

fn add(folder: &Path, inside: &str, list: &mut String) {
    let mut all: Vec<_> = fs::read_dir(folder).unwrap().map(|e| e.unwrap()).collect();
    all.sort_by_key(|entry| entry.file_name());
    for entry in all {
        let name = format!("{inside}{}", entry.file_name().to_str().unwrap());
        if entry.path().is_dir() {
            add(&entry.path(), &format!("{name}\\"), list);
        } else {
            list.push_str(&format!("({name:?}, include_bytes!({:?})),", entry.path()));
        }
    }
}
