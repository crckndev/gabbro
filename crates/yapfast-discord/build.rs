//! Builds the bridges to NetEq, the jitter buffer, and to Google congestion
//! control, both in the libwebrtc archive webrtc-sys links, against that
//! archive's own headers.

#[path = "../yapfast-core/build/clang.rs"]
mod clang;

fn main() {
    println!("cargo:rerun-if-changed=native/playout.cc");
    println!("cargo:rerun-if-changed=native/bandwidth.cc");
    println!("cargo:rerun-if-changed=../yapfast-core/build/clang.rs");
    println!("cargo:rerun-if-env-changed=LK_CUSTOM_WEBRTC");
    let include = webrtc_sys_build::webrtc_dir().join("include");
    let mut playout = cc::Build::new();
    playout
        .cpp(true)
        .file("native/playout.cc")
        .file("native/bandwidth.cc")
        .include(&include)
        .include(include.join("third_party/abseil-cpp"))
        .std("c++20")
        .flag("-Wno-deprecated-declarations")
        // libwebrtc's headers mark some pointers and not others.
        .flag("-Wno-nullability-completeness")
        .flag("-Wno-unused-parameter")
        .warnings(true);
    clang::use_clang_cl(&mut playout);
    // The toolchain sets its own hardening mode.
    for (key, value) in webrtc_sys_build::webrtc_defines() {
        if key != "_LIBCPP_HARDENING_MODE" {
            playout.define(&key, value.as_deref());
        }
    }
    playout.compile("yapfast_playout");
}
