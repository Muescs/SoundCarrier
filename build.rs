fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("varlik/soundcarrier.ico");
        r.set("ProductName", "SoundCarrier");
        r.set("FileDescription", "SoundCarrier - şifreli sesli sohbet");
        r.compile().expect("kaynak derlenemedi");
    }
}
