fn main() -> Result<(), Box<dyn std::error::Error>> {
    esp_idf_sys::link_patches();
    mintley_esp_os::run(&[mintley_esp_os::BundledApp {
        id: "clock",
        wasm: include_bytes!("../../../target/factory-apps/wasm32-unknown-unknown/release/clock.wasm"),
    }])
}
