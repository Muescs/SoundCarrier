fn main() {
    println!("cargo:rerun-if-changed=../SoundCarrier.exe");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../varlik/soundcarrier.ico");
    r.set("ProductName", "SoundCarrier Kurulum");
    r.set("FileDescription", "SoundCarrier kurulum programı");
    r.compile().expect("kaynak derlenemedi");
}
