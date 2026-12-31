fn main() {
    println!("cargo:rerun-if-changed=src/macos_bridge.m");
    cc::Build::new()
        .file("src/macos_bridge.m")
        .flag("-fobjc-arc")
        .flag("-fmodules")
        .compile("tinyhand_macos_bridge");

    println!("cargo:rustc-link-lib=framework=Cocoa");
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    println!("cargo:rustc-link-lib=framework=ApplicationServices");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
}
