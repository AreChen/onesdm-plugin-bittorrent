use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let component = |key| {
        env::var(key)
            .expect("Cargo supplies version components")
            .parse::<u16>()
            .expect("Windows version components must fit in 16 bits")
    };
    let major = component("CARGO_PKG_VERSION_MAJOR");
    let minor = component("CARGO_PKG_VERSION_MINOR");
    let patch = component("CARGO_PKG_VERSION_PATCH");
    let version = format!("{major}.{minor}.{patch}");
    let binary = env!("CARGO_PKG_NAME");
    let resource = format!(
        r#"1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "PlayOnes\0"
      VALUE "FileDescription", "OnesDM BitTorrent\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "OriginalFilename", "{binary}.exe\0"
      VALUE "ProductName", "OnesDM\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR"))
        .join("onesdm-bittorrent-version.rc");
    fs::write(&path, resource).expect("write the Windows version resource");
    embed_resource::compile_for(&path, [binary], embed_resource::NONE)
        .manifest_required()
        .expect("embed OnesDM Windows version information");
}
