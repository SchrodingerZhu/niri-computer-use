fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        pkg_config::Config::new().probe("gtk-layer-shell-0")?;
    }
    tauri_build::build();
    Ok(())
}
