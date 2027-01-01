//! Gives the Windows program its icon, version and manifest, which Explorer, the taskbar and the shortcuts show.

fn main() {
    println!("cargo:rerun-if-env-changed=ORC_VERSION");
    #[cfg(windows)]
    {
        use std::path::Path;
        let version = std::env::var("ORC_VERSION").unwrap_or_else(|_| "0.0.0".into());
        let (icon, manifest) = (Path::new("assets/icon.ico"), Path::new("installer/app.manifest"));
        let resources = rune_update::win_install::resources::Resources::new(icon, manifest, "orc-rune.exe", &version);
        rune_update::win_install::resources::embed(&resources.names("orc on Rune", "orc-rune", "orc")).unwrap();
    }
}
