fn main() {
    #[cfg(feature = "jxr")]
    compile_jxrlib();
}

#[cfg(feature = "jxr")]
fn compile_jxrlib() {
    use std::path::Path;
    let root = Path::new("vendor/jxrlib");
    let mut build = cc::Build::new();
    build
        .file("src/jxr_native.c")
        .include(root.join("common/include"))
        .include(root.join("image/sys"))
        .include(root.join("jxrgluelib"))
        .define("__ANSI__", None)
        .define("NDEBUG", None)
        .define("DISABLE_PERF_MEASUREMENT", None)
        .warnings(false);
    for (folder, files) in [
        (
            "image/sys",
            "adapthuff image strcodec strPredQuant strTransform perfTimerANSI memory_lim",
        ),
        (
            "image/decode",
            "decode postprocess segdec strdec strInvTransform strPredQuantDec JXRTranscode",
        ),
        (
            "image/encode",
            "encode segenc strenc strFwdTransform strPredQuantEnc",
        ),
        ("jxrgluelib", "JXRGlue JXRGlueJxr JXRGluePFC JXRMeta"),
    ] {
        for file in files.split_whitespace() {
            build.file(root.join(folder).join(format!("{file}.c")));
        }
    }
    println!("cargo:rerun-if-changed=vendor/jxrlib");
    println!("cargo:rerun-if-changed=src/jxr_native.c");
    build.compile("aiv_jxrlib");
}
