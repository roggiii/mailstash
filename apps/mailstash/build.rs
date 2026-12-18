//! Embeds the program icon into the Windows executable; other systems need nothing here.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/icon.ico");
        if let Err(err) = resource.compile() {
            // A missing resource compiler must not keep the program from building.
            println!("cargo:warning=the icon was not embedded: {err}");
        }
    }
}
