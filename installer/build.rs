fn main() {
    // costruisci.ps1 indica qui il pacchetto NSIS da includere.
    println!("cargo:rerun-if-env-changed=OPALCAST_PACCHETTO");
    println!("cargo:rerun-if-changed={}", std::env::var("OPALCAST_PACCHETTO").expect("usa costruisci.ps1"));
    tauri_build::build()
}
