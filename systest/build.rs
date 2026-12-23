use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// `--extern` and `-L dependency` arguments for the crates xz-sys depends on.
///
/// Cargo does not tell a build script where the dependencies of its package are, and the layout
/// of its build directory is not a stable interface: `target/debug/deps` is gone since 1.100. So
/// build them here and take the paths from cargo's JSON messages.
fn dependency_args(out_dir: &Path, externs: &[&str]) -> Vec<String> {
    // The cargo that runs this build script holds the lock of its own directories.
    let target_dir = out_dir.join("xz-sys-deps");
    let output = Command::new(env::var_os("CARGO").unwrap())
        .args(["check", "--lib", "--message-format=json"])
        .args(["--manifest-path", "../xz-sys/Cargo.toml"])
        .args(["--target", &env::var("TARGET").unwrap()])
        .arg("--target-dir")
        .arg(&target_dir)
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "cargo check of xz-sys failed");

    let mut args = Vec::new();
    let mut missing = externs.to_vec();
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let message: Value = serde_json::from_str(line).unwrap();
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let filenames = message["filenames"].as_array().unwrap();
        let Some(rmeta) = filenames
            .iter()
            .filter_map(Value::as_str)
            .find(|name| name.ends_with(".rmeta"))
        else {
            continue;
        };
        let dir = Path::new(rmeta).parent().unwrap().display();
        args.push(format!("-L dependency=\"{dir}\""));

        let name = message["target"]["name"].as_str().unwrap();
        if let Some(i) = missing.iter().position(|&krate| krate == name) {
            args.push(format!("--extern {name}=\"{rmeta}\""));
            missing.swap_remove(i);
        }
    }
    assert!(missing.is_empty(), "cargo built no {missing:?} for xz-sys");
    args.sort();
    args.dedup();
    args
}

fn write_rustc_wrapper(out_dir: &Path, args: &[String]) -> PathBuf {
    let real_rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let wrapper = if cfg!(windows) {
        out_dir.join("ctest-rustc.bat")
    } else {
        out_dir.join("ctest-rustc.sh")
    };

    let args = args.join(" ");
    let script = if cfg!(windows) {
        format!("@echo off\r\n\"{real_rustc}\" {args} %*\r\n")
    } else {
        format!("#!/bin/sh\nexec \"{real_rustc}\" {args} \"$@\"\n")
    };

    fs::write(&wrapper, script).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&wrapper).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&wrapper, perms).unwrap();
    }

    wrapper
}

fn main() {
    let use_rs_sys = env::var_os("CARGO_FEATURE_XZ_SYS").is_some();
    let use_parallel = env::var_os("CARGO_FEATURE_PARALLEL").is_some();
    if !use_rs_sys {
        panic!("Enable feature: xz-sys");
    }

    let mut cfg = ctest::TestGenerator::new();
    // Reuse vendored upstream headers to verify C header compatibility.
    cfg.include("../vendor/xz/src/liblzma/api");

    cfg.header("lzma.h");
    cfg.rename_struct_ty(|ty| Some(ty.to_string()));
    cfg.rename_union_ty(|ty| Some(ty.to_string()));
    cfg.define("LZMA_API_STATIC", None);
    cfg.skip_struct(move |s| matches!(s.ident(), "StaticAllocator"));
    cfg.skip_static(move |s| matches!(s.ident(), "C_ALLOCATOR"));
    cfg.skip_fn(move |f| {
        (!use_parallel
            && matches!(
                f.ident(),
                "lzma_stream_decoder_mt"
                    | "lzma_stream_encoder_mt"
                    | "lzma_stream_encoder_mt_memusage"
            ))
            || matches!(f.ident(), "malloc" | "calloc" | "free")
    });
    cfg.skip_alias(move |n| matches!(n.ident(), "__enum_ty" | "c_enum" | "lzma_reserved_enum"));

    let rust_api = "../xz-sys/src/lib.rs";

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let args = dependency_args(&out_dir, &["libc", "xz_core"]);
    let rustc_wrapper = write_rustc_wrapper(&out_dir, &args);
    env::set_var("RUSTC", &rustc_wrapper);
    ctest::generate_test(&mut cfg, rust_api, "all.rs").unwrap();
}
