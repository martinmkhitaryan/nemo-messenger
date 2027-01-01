//! The camera of a computer is reached through its own interface, in its own language.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/camera_mac.m");
    println!("cargo::rerun-if-changed=src/camera_linux.c");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => {
            cc::Build::new()
                .file("src/camera_mac.m")
                .flag("-fobjc-arc")
                .compile("nemo_camera");
            for framework in ["AVFoundation", "CoreMedia", "CoreVideo", "Foundation"] {
                println!("cargo::rustc-link-lib=framework={framework}");
            }
        }
        Ok("linux") => cc::Build::new()
            .file("src/camera_linux.c")
            .compile("nemo_camera"),
        _ => {}
    }
}
