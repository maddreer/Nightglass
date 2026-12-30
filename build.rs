fn main() {
    println!("cargo:rerun-if-changed=assets/nightglass.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/nightglass.ico").set("ProductName", "Nightglass").set("FileDescription", "Nightglass");
        if let Err(e) = resource.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
    // Built for Windows on Linux, the icon and version go in with MinGW's resource compiler.
    #[cfg(not(windows))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let (out, version) = (std::env::var("OUT_DIR").unwrap(), std::env::var("CARGO_PKG_VERSION").unwrap());
        let numbers = version.replace('.', ",");
        let script = format!(
            r#"1 ICON "assets/nightglass.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "ProductName", "Nightglass"
      VALUE "FileDescription", "Nightglass"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
        );
        std::fs::write(format!("{out}/nightglass.rc"), script).unwrap();
        let made = std::process::Command::new("x86_64-w64-mingw32-windres")
            .args([&format!("{out}/nightglass.rc"), "-O", "coff", "-o", &format!("{out}/nightglass.res")])
            .status();
        match made {
            Ok(status) if status.success() => println!("cargo:rustc-link-arg-bins={out}/nightglass.res"),
            _ => println!("cargo:warning=icon not embedded"),
        }
    }
}
