fn main() {
    println!("cargo::rustc-check-cfg=cfg(embedded_payload)");
    println!("cargo:rerun-if-env-changed=DOOGLE_PRO_PAYLOAD");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("doogle.ico");
    std::fs::write(&ico, doogle_core::icon::build_ico()).unwrap();
    println!("cargo:rerun-if-changed=build.rs");

    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") {
        let rc_path = out.join("doogle.rc");
        let manifest = out.join("doogle.manifest");
        std::fs::write(&manifest, doogle_core::install::windows_application_manifest()).unwrap();
        std::fs::write(
            &rc_path,
            "1 ICON \"doogle.ico\"\n1 24 \"doogle.manifest\"\n",
        )
        .unwrap();
        let windres = if target.contains("gnu") {
            "x86_64-w64-mingw32-windres"
        } else {
            "windres"
        };
        let status = std::process::Command::new(windres)
            .current_dir(&out)
            .args(["-O", "coff", "-i", "doogle.rc", "-o", "doogle.res"])
            .status()
            .unwrap_or_else(|err| panic!("{windres} failed to start: {err}"));
        if !status.success() {
            panic!("{windres} failed while embedding the icon and compatibility manifest");
        }
        let res = out.join("doogle.res");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }

    if let Ok(payload) = std::env::var("DOOGLE_PRO_PAYLOAD") {
        if std::path::Path::new(&payload).is_file() {
            std::fs::copy(&payload, out.join("payload.exe")).unwrap();
            println!("cargo:rustc-cfg=embedded_payload");
            println!("cargo:rerun-if-changed={payload}");
        }
    }
}
