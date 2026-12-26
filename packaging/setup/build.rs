fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=resources.rc");
        println!("cargo:rerun-if-changed=../../app.manifest");
        println!("cargo:rerun-if-changed=../../app.ico");
        println!("cargo:rerun-if-changed=payload.tar.gz");
        embed_resource::compile("resources.rc", embed_resource::NONE);
    }
}
