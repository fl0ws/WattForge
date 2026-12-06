fn main() {
    // The UI is embedded in the binary: rebuild when any page changes.
    println!("cargo:rerun-if-changed=ui");
    tauri_build::build()
}
