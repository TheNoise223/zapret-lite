fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.manifest");
        println!("cargo:rerun-if-changed=resources.rc");
        println!("cargo:rerun-if-changed=app.ico");
        println!("cargo:rerun-if-changed=app_light.ico");
        println!("cargo:rerun-if-changed=tray_on.ico");
        println!("cargo:rerun-if-changed=tray_off.ico");
        println!("cargo:rerun-if-changed=tray_warn.ico");
        println!("cargo:rerun-if-changed=tray_on_light.ico");
        println!("cargo:rerun-if-changed=tray_off_light.ico");
        println!("cargo:rerun-if-changed=tray_warn_light.ico");
        embed_resource::compile_for(
            "resources.rc",
            &["zapret-lite", "zapret-lite-svc"],
            embed_resource::NONE,
        );
    }
}
