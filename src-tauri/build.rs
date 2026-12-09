fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_dictation();
        println!("cargo:rerun-if-changed=native/terminal.m");
        println!("cargo:rustc-link-lib=framework=AppKit");
        cc::Build::new()
            .file("native/terminal.m")
            .flag("-fobjc-arc")
            .compile("comarchy_terminal");
    }
    tauri_build::build()
}

fn build_dictation() {
    use std::{env, path::PathBuf, process::Command};

    println!("cargo:rerun-if-changed=native/dictation.swift");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => panic!("Unsupported macOS architecture"),
    };
    let swift = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .expect("Find Swift compiler");
    assert!(
        swift.status.success(),
        "Install the macOS command line tools"
    );
    let swift = PathBuf::from(String::from_utf8(swift.stdout).unwrap().trim());
    let swift_libs = swift.parent().unwrap().join("../lib/swift/macosx");
    let library = output.join("libcomarchy_dictation.a");
    let status = Command::new("xcrun")
        .args(["--sdk", "macosx", "swiftc"])
        .args(["-target", &format!("{arch}-apple-macos11.0")])
        .args(["-parse-as-library", "-emit-library", "-static", "-O"])
        .args([
            "-module-name",
            "ComarchyDictation",
            "native/dictation.swift",
            "-o",
        ])
        .arg(library)
        .status()
        .expect("Compile native dictation");
    assert!(status.success(), "Could not compile native dictation");
    println!("cargo:rustc-link-search=native={}", output.display());
    println!("cargo:rustc-link-search=native={}", swift_libs.display());
    println!("cargo:rustc-link-lib=static=comarchy_dictation");
    // Swift's executable linker normally supplies this for libswift_Concurrency.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
