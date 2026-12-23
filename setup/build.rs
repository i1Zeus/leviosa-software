fn main() {
    println!("cargo:rerun-if-env-changed=LEVIOSA_EXE");
    println!("cargo:rerun-if-changed={}", std::env::var("LEVIOSA_EXE").expect("set LEVIOSA_EXE to the built app"));
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../icon.ico");
    res.set("ProductName", "Leviosa Software");
    res.set("FileDescription", "Leviosa Software Setup");
    res.compile().expect("could not embed the icon");
}
