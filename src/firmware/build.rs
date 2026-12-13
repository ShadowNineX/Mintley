mod stock;

fn main() {
    stock::generate();
    embuild::espidf::sysenv::output();
}
