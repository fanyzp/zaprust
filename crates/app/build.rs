//! Build-time capture for the About page: the short git hash of
//! the checkout being built and the target triple. Hand-rolled
//! (no vergen dependency); degrades gracefully to "unknown" when
//! git or a checkout is unavailable, a source tarball build must
//! never fail because of this.

use std::process::Command;

fn main() {
    embed_windows_icon();
    // CI may pin the build code explicitly (e.g. to the tagged commit);
    // it wins over whatever checkout git sees.
    println!("cargo:rerun-if-env-changed=WHATSHEAVEN_BUILD_SHA");
    let hash = std::env::var("WHATSHEAVEN_BUILD_SHA")
        .ok()
        .map(|s| s.trim().chars().take(7).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(git_short_hash);
    println!("cargo:rustc-env=WHATSHEAVEN_GIT_HASH={hash}");
    let target = std::env::var("TARGET").unwrap_or_else(|_| "unknown".to_owned());
    println!("cargo:rustc-env=WHATSHEAVEN_TARGET={target}");
    // Re-run when HEAD moves.
    println!("cargo:rerun-if-changed=../../.git/HEAD");
}

/// Embed the brand icon into the Windows executable itself, so
/// whatsheaven.exe carries it in Explorer, the taskbar and Alt-Tab.
/// The Inno shortcuts already point at the same .ico, but a bare
/// copy of the exe would otherwise wear the generic glyph. Inert
/// on every non-Windows target: the gate reads the target the
/// build is for, never the host running the build.
fn embed_windows_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR")
        .expect("cargo sets CARGO_MANIFEST_DIR for build scripts");
    let icon = std::path::Path::new(&manifest_dir).join("../../packaging/windows/whatsheaven.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon.to_str().expect("the packaged icon path is valid UTF-8"));
    res.compile().expect("failed to embed the Windows icon resource");
}

fn git_short_hash() -> String {
    Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}
