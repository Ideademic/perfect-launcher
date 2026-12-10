//! Print the CurseForge fingerprint and SHA-1 of files: `cargo run -p launcher-core --example fingerprint -- <file>...`
fn main() {
    for f in std::env::args().skip(1) {
        let b = std::fs::read(&f).expect("read");
        println!("{} {} {}", launcher_core::content::identify::curseforge_fingerprint(&b), launcher_core::skins::sha1_hex(&b), f);
    }
}
