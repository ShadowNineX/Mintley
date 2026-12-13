#[path = "../../drivers/esp/mod.rs"]
mod drivers;
#[path = "../../os/esp/mod.rs"]
mod os;
#[path = "../../apps/trmnl/esp/mod.rs"]
mod trmnl;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    esp_idf_sys::link_patches();
    os::run(&[os::BundledApp {
        id: "clock",
        wasm: include_bytes!(
            "../../../target/factory-apps/wasm32-unknown-unknown/release/clock.wasm.gz"
        ),
    }])
}
