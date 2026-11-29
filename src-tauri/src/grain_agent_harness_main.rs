//! Dedicated debug-only acceptance executable; never an installer target.
fn main() {
    // The supervisor launches the current executable to host inference.
    if handy_app_lib::engine_supervisor::is_worker_invocation() {
        std::process::exit(handy_app_lib::engine_supervisor::run_worker());
    }
    handy_app_lib::run(handy_app_lib::CliArgs::default());
}
