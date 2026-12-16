//! Gives SecondScreen.exe its icon for the taskbar, Start and Explorer.
fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    winresource::WindowsResource::new().set_icon("icon.ico").compile().unwrap();
}
