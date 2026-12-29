#[cfg(target_os = "windows")]
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/nexus-app-icon.svg");
    #[cfg(target_os = "windows")]
    embed_windows_icon();
}

#[cfg(target_os = "windows")]
fn embed_windows_icon() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let root = manifest.join("../..");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let ico = out.join("nexus-app-icon.ico");
    let rc = out.join("nexus.rc");
    let res = out.join("nexus.res");
    let svg = root.join("assets/icons/nexus-app-icon.svg");

    let image = Command::new("magick")
        .arg(&svg)
        .args(["-define", "icon:auto-resize=256,128,64,48,32,16"])
        .arg(&ico)
        .status()
        .expect("ImageMagick is required to generate the NEXUS Windows icon");
    assert!(image.success(), "could not generate the NEXUS Windows icon");

    let ico_path = ico.to_string_lossy().replace('\\', "\\\\");
    fs::write(&rc, format!("IDI_ICON1 ICON \"{ico_path}\"\n"))
        .expect("could not write Windows icon resource");
    let compiled = Command::new("rc.exe")
        .arg("/nologo")
        .arg(format!("/fo{}", res.display()))
        .arg(&rc)
        .status()
        .expect("Windows Resource Compiler (rc.exe) is required");
    assert!(
        compiled.success(),
        "could not compile the NEXUS Windows icon resource"
    );
    println!("cargo:rustc-link-arg-bin=nexus={}", res.display());
}
