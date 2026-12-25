//! ฝังไอคอนลง exe ทั้งสองชื่อ
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets/skirnir.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // ต้อง compile แยกทีละ binary ถ้าเรียก compile() รวมจะได้ resource ซ้ำ
        for binary in ["skirnir", "skr"] {
            winresource::WindowsResource::new().set_icon("assets/skirnir.ico").compile_for(binary)?;
        }
    }
    Ok(())
}
