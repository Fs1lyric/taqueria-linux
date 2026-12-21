//! Embeds the taqueria icon as resource 1 (exe, taskbar, tray) and the version info (the name
//! Task Manager shows). Skipped if the Windows SDK's rc.exe isn't around.
use std::{env, path::PathBuf, process::Command};

fn rc_exe() -> Option<PathBuf> {
    if let Some(p) = env::var_os("RC") {
        return Some(p.into());
    }
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&kits).ok()?.flatten().map(|e| e.path().join(r"x64\rc.exe")).filter(|p| p.exists()).collect();
    versions.sort();
    versions.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The icon resource is a Windows thing; Linux gets it from the .desktop file.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=../../assets/brand/taqueria.ico");
    let Some(rc) = rc_exe() else {
        println!("cargo:warning=rc.exe not found; building without the taqueria icon");
        return;
    };
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res = out.join("app.res");
    // The icon plus a version block: Task Manager and the Start menu show FileDescription, not "taqueria.exe".
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/brand/taqueria.ico");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<u32> = version.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).chain([0; 4]).take(4).collect();
    let comma = nums.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let rc_text = format!(
        "1 ICON \"{}\"\n1 VERSIONINFO\nFILEVERSION {comma}\nPRODUCTVERSION {comma}\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n  BLOCK \"040904B0\"\n  BEGIN\n   VALUE \"FileDescription\", \"Taqueria\"\n   VALUE \"ProductName\", \"Taqueria\"\n   VALUE \"FileVersion\", \"{version}\"\n   VALUE \"ProductVersion\", \"{version}\"\n   VALUE \"OriginalFilename\", \"taqueria.exe\"\n  END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n  VALUE \"Translation\", 0x409, 1200\n END\nEND\n",
        icon.display().to_string().replace('\\', "\\\\")
    );
    let rc_file = out.join("app.rc");
    std::fs::write(&rc_file, rc_text).unwrap();
    let ok = Command::new(rc).args(["/nologo", "/fo"]).arg(&res).arg(&rc_file).status().is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        println!("cargo:warning=rc.exe failed; building without the taqueria icon");
    }
}
