fn version_commas(version: &str) -> String {
    let mut parts: Vec<&str> = version.split('.').collect();
    while parts.len() < 4 {
        parts.push("0");
    }
    parts.truncate(4);
    parts.join(",")
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(embedded_payload)");
    println!("cargo:rerun-if-env-changed=DOOGLE_PRO_PAYLOAD");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("doogle.ico");
    let icon_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/doogle.ico");
    println!("cargo:rerun-if-changed={}", icon_src.display());
    std::fs::write(&ico, doogle_core::icon::build_ico()).unwrap();
    println!("cargo:rerun-if-changed=build.rs");

    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") {
        let rc_path = out.join("doogle.rc");
        let manifest = out.join("doogle.manifest");
        std::fs::write(&manifest, doogle_core::install::windows_application_manifest()).unwrap();
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.3-rc3".into());
        let numeric = version_commas(&doogle_core::version::windows_file_version(&version));
        std::fs::write(
            &rc_path,
            format!(
                "1 ICON \"doogle.ico\"\n1 24 \"doogle.manifest\"\n1 VERSIONINFO\nFILEVERSION {numeric}\nPRODUCTVERSION {numeric}\nFILEFLAGSMASK 0x3fL\nFILEFLAGS 0\nFILEOS 0x40004L\nFILETYPE 0x1L\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n    BLOCK \"040904B0\"\n    BEGIN\n      VALUE \"CompanyName\", \"Doogle Pro\"\n      VALUE \"FileDescription\", \"Doogle Pro\"\n      VALUE \"FileVersion\", \"{version}\"\n      VALUE \"InternalName\", \"DooglePro\"\n      VALUE \"OriginalFilename\", \"DooglePro.exe\"\n      VALUE \"ProductName\", \"Doogle Pro\"\n      VALUE \"ProductVersion\", \"{version}\"\n    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n  END\nEND\n"
            ),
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
