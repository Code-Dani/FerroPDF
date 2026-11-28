fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/app.ico");
    println!("cargo:rerun-if-changed=../../Cargo.toml");

    #[cfg(windows)]
    {
        let version = env!("CARGO_PKG_VERSION");
        let parts: Vec<u64> = version
            .split('.')
            .map(|s| s.parse::<u64>().unwrap_or(0))
            .collect();
        let major = parts.first().copied().unwrap_or(1);
        let minor = parts.get(1).copied().unwrap_or(0);
        let patch = parts.get(2).copied().unwrap_or(0);
        let packed_version = (major << 48) | (minor << 32) | (patch << 16);
        let four_part = format!("{major}.{minor}.{patch}.0");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/app.ico")
            .set_manifest(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity type="win32" name="FerroPDF.Desktop" version="1.3.0.0" processorArchitecture="*"/>
  <description>FerroPDF — Fast Open-Source PDF Editor in Rust</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
    </application>
  </compatibility>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#,
            )
            .set_version_info(winresource::VersionInfo::FILEVERSION, packed_version)
            .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed_version)
            .set("FileVersion", &four_part)
            .set("ProductVersion", &four_part)
            .set("ProductName", "FerroPDF")
            .set(
                "FileDescription",
                "FerroPDF — Fast Open-Source PDF Editor in Rust",
            )
            .set("OriginalFilename", "ferropdf.exe")
            .set("InternalName", "ferropdf")
            .set("CompanyName", "FerroPDF Open-Source Project")
            .set(
                "LegalCopyright",
                "Copyright (c) 2026 FerroPDF Contributors (MIT OR Apache-2.0)",
            );

        if let Err(err) = res.compile() {
            println!("cargo:warning=Failed to embed Windows PE resources: {err}");
        }
    }
}
