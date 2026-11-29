//! Dedicated debug-only acceptance executable; never an installer target.
fn main() {
    grain_app_lib::run(grain_app_lib::CliArgs::default());
}
