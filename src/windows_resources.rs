use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/icons/Gedcompadre.rc");
    println!("cargo:rerun-if-changed=src/icons/Gedcompadre.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        let resource = out.join("gedcompadre.res");
        let mut cmd = Command::new("rc.exe");
        cmd.args(["/nologo", "/fo"])
            .arg(&resource)
            .arg("Gedcompadre.rc");
        (cmd, resource)
    } else {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
        let tool = env::var("WINDRES").unwrap_or_else(|_| {
            if cfg!(windows) {
                "windres".into()
            } else {
                format!("{arch}-w64-mingw32-windres")
            }
        });
        let resource = out.join("gedcompadre-icon.o");
        let mut cmd = Command::new(tool);
        cmd.args(["-i", "Gedcompadre.rc", "-O", "coff", "-o"])
            .arg(&resource);
        (cmd, resource)
    };
    let status = compiler
        .current_dir("src/icons")
        .status()
        .expect("Windows resource compiler");
    assert!(status.success(), "Failed to compile Gedcompadre icon");
    println!(
        "cargo:rustc-link-arg-bin=gedcompadre={}",
        resource.display()
    );
}
