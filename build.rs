fn main() {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("icon.ico");
    res.set("ProductName", "Leviosa Software");
    res.set("FileDescription", "Leviosa Software");
    res.compile().expect("could not embed the icon");
}
