use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=data/icons.gresource.xml");
    println!("cargo:rerun-if-changed=data/org.example.MatrixNativeDev.svg");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("icons.gresource");
    let status = Command::new("glib-compile-resources")
        .args(["data/icons.gresource.xml", "--sourcedir=data", "--target"])
        .arg(output)
        .status()
        .expect("glib-compile-resources is required to embed the app icon");
    assert!(status.success(), "Could not compile the app icon resource");
}
