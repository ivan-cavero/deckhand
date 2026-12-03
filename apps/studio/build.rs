//! Embeds the application icon and version block into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let get = |key: &str| std::env::var(key).unwrap_or_else(|_| "0".to_owned());
    let macros = [
        format!("VER_MAJOR={}", get("CARGO_PKG_VERSION_MAJOR")),
        format!("VER_MINOR={}", get("CARGO_PKG_VERSION_MINOR")),
        format!("VER_PATCH={}", get("CARGO_PKG_VERSION_PATCH")),
        format!("VER_STR=\"{}\"", get("CARGO_PKG_VERSION")),
    ];
    if let Err(error) = embed_resource::compile("assets/app.rc", macros).manifest_required() {
        panic!("could not embed the Windows resources: {error}");
    }
}
