fn main() {
    let code = doogle_core::app::run();
    if code != 0 {
        std::process::exit(code);
    }
}
