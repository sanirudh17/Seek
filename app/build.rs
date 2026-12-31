fn main() {
    println!("cargo:rerun-if-changed=assets/seek.rc");
    println!("cargo:rerun-if-changed=assets/seek.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("assets/seek.rc", ["seek"], embed_resource::NONE)
            .manifest_required()
            .expect("compile Seek application icon");
    }
    dialog_dll();
    // GPUI's nested settings layout needs room in unoptimized MSVC builds.
    // Windows reserves this address space and commits stack pages on demand.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=seek=/STACK:8388608");
    }
}

/// seek_dialog.dll (crates/seek-dialog), built here and embedded in seek.exe:
/// Seek writes it out when its Open and Save dialogs are turned on. Shipped
/// as its own file, Seek 1.2.2's updater would refuse every later package,
/// and apps that used the dialog keep the file loaded, so it could not be
/// replaced in place. Built in a target folder of its own; an empty file
/// where it cannot be built (the switch then says it is unavailable).
fn dialog_dll() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let embedded = out.join("seek_dialog.dll");
    let dialog = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/seek-dialog");
    for path in ["src/lib.rs", "src/ipc.rs", "src/proto.rs", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={}", dialog.join(path).display());
    }
    println!("cargo:rerun-if-env-changed=SEEK_SKIP_DIALOG_DLL");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if !windows || std::env::var_os("SEEK_SKIP_DIALOG_DLL").is_some() {
        std::fs::write(&embedded, []).unwrap();
        return;
    }
    let target = std::env::var("TARGET").unwrap();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    // Keep the nested target directory short (avoiding Windows MAX_PATH /
    // LNK1104 when building inside worktrees) while staying separate from the
    // outer Cargo lock.
    let dialog_target = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target"))
        .join("dialog-target");
    let built = std::process::Command::new(cargo)
        // Light: no whole-program LTO, two jobs, so building Seek does not
        // take over the machine.
        .args(["build", "--release", "--lib", "-j", "2", "--target", &target])
        .args(["--config", "profile.release.lto=false", "--config", "profile.release.codegen-units=16"])
        .arg("--manifest-path")
        .arg(dialog.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&dialog_target)
        // (Seek's own flags carry over, so a release DLL gets the same
        // static CRT and path remapping as seek.exe.)
        .env_remove("CARGO_TARGET_DIR")
        .status();
    let dll = dialog_target.join(&target).join("release").join("seek_dialog.dll");
    match built {
        Ok(status) if status.success() && dll.is_file() => {
            std::fs::copy(&dll, &embedded).unwrap();
        }
        other => {
            println!("cargo:warning=seek_dialog.dll was not built ({other:?}); Open and Save dialogs are unavailable in this build");
            std::fs::write(&embedded, []).unwrap();
        }
    }
}
