fn main() {
    println!("cargo:rerun-if-env-changed=AURALIS_TEST_BUILD");
    let execution_level = if std::env::var("AURALIS_TEST_BUILD").ok().as_deref() == Some("1") {
        "asInvoker"
    } else {
        "requireAdministrator"
    };
    let mut windows = tauri_build::WindowsAttributes::new();
    windows = windows.app_manifest(
        &format!(
            r#"
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <!-- Tauri imports TaskDialogIndirect, which requires Common Controls v6. -->
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="{execution_level}" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#
        ),
    );
    let attrs = tauri_build::Attributes::new().windows_attributes(windows);
    tauri_build::try_build(attrs).expect("failed to run Tauri build script");
}
