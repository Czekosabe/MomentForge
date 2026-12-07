//! Build script of `mf-library` (Task 018/019, official icon): embeds the OFFICIAL MomentForge icon symbol into the Windows executable (file icon in Explorer, taskbar
//! and Alt-Tab fall-back) WITHOUT a new package and without a resource compiler.
//!
//! The icon is the owner's official icon symbol (`assets/branding/ikona momentforge.png`, Task 019; the full logo has lettering that is unreadable at small sizes), converted only by scaling and by container conversion into the multi-size file
//! `assets/branding/derived/MomentForge.ico` (see `scripts/make-branding-icons.ps1` and `docs/BRANDING.md`). This script reads that ICO and writes a minimal
//! Win32 `.res` file (RT_ICON images + one RT_GROUP_ICON) into `OUT_DIR`, which the MSVC linker accepts directly. The ICO entries are PNG-compressed images
//! (supported since Windows Vista), copied byte for byte: nothing is re-encoded, recoloured or redrawn here.
//!
//! If the ICO is missing the build fails (a hard error, never a silent fall-back to the default icon).

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// `MOVEABLE | PURE | DISCARDABLE` as written by the resource compiler for icons
const ICON_MEM_FLAGS: u16 = 0x1030;

fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn rd_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// One resource record of a `.res` file with numeric type and name (header size 32 bytes, DWORD aligned).
fn put_resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    put_u32(out, data.len() as u32);
    put_u32(out, 32); // header size
    put_u16(out, 0xFFFF);
    put_u16(out, kind);
    put_u16(out, 0xFFFF);
    put_u16(out, id);
    put_u32(out, 0); // data version
    put_u16(out, ICON_MEM_FLAGS);
    put_u16(out, 0); // language neutral
    put_u32(out, 0); // version
    put_u32(out, 0); // characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// `<short commit>` (+`+zmiany lokalne` when the working tree differs from it) for the About window; never fails the build.
fn build_id() -> String {
    use std::process::Command;
    let run = |args: &[&str]| -> Option<String> {
        let o = Command::new("git").args(args).output().ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    match run(&["rev-parse", "--short=9", "HEAD"]) {
        Some(h) if !h.is_empty() => {
            let dirty = run(&["status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|s| !s.is_empty());
            if dirty {
                format!("{h}+zmiany lokalne")
            } else {
                h
            }
        }
        _ => "brak informacji o wersji (Git niedostępny przy budowaniu)".to_string(),
    }
}

fn main() {
    println!("cargo:rustc-env=MF_BUILD_ID={}", build_id());
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/index");
    // an edit of a tracked file changes neither HEAD nor the index: watch the source trees so that "zmiany lokalne" is never stale
    for dir in [
        "../../crates",
        "../../poc",
        "../../Cargo.toml",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={dir}");
    }
    println!("cargo:rerun-if-changed=build.rs");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest.join("../../assets/branding/derived/MomentForge.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = fs::read(&ico_path).unwrap_or_else(|e| {
        panic!(
            "the official icon {} is missing ({e}): run scripts/make-branding-icons.ps1",
            ico_path.display()
        )
    });
    assert!(
        ico.len() > 6 && rd_u16(&ico, 0) == 0 && rd_u16(&ico, 2) == 1,
        "not an ICO file"
    );
    let count = rd_u16(&ico, 4) as usize;
    assert!(
        count > 0 && ico.len() >= 6 + 16 * count,
        "ICO directory is truncated"
    );

    let mut res = Vec::new();
    // the mandatory empty first record
    put_u32(&mut res, 0);
    put_u32(&mut res, 32);
    put_u16(&mut res, 0xFFFF);
    put_u16(&mut res, 0);
    put_u16(&mut res, 0xFFFF);
    put_u16(&mut res, 0);
    res.extend_from_slice(&[0u8; 16]);

    let mut group = Vec::new();
    put_u16(&mut group, 0);
    put_u16(&mut group, 1);
    put_u16(&mut group, count as u16);
    for i in 0..count {
        let e = 6 + 16 * i;
        let size = rd_u32(&ico, e + 8) as usize;
        let offset = rd_u32(&ico, e + 12) as usize;
        assert!(offset + size <= ico.len(), "ICO image {i} is truncated");
        let id = (i + 1) as u16;
        put_resource(&mut res, RT_ICON, id, &ico[offset..offset + size]);
        // GRPICONDIRENTRY: the same fields as the ICO entry, with a 16-bit resource id instead of the file offset
        group.extend_from_slice(&ico[e..e + 12]);
        put_u16(&mut group, id);
    }
    // the group id 1 is the first icon of the executable (the one Explorer shows)
    put_resource(&mut res, RT_GROUP_ICON, 1, &group);

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("momentforge-icon.res");
    fs::write(&out, &res).expect("write the .res file");
    // only the window program carries the icon
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
