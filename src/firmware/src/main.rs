#[path = "../../drivers/esp/mod.rs"]
mod drivers;
#[path = "../../os/esp/mod.rs"]
mod os;
mod reports;
mod trmnl;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    esp_idf_sys::link_patches();
    os::run()
}
