//! Dedicated debug-only acceptance executable; never an installer target.
fn main() {
    // The supervisor launches the current executable to host inference.
    if grain_app_lib::engine_supervisor::is_worker_invocation() {
        std::process::exit(grain_app_lib::engine_supervisor::run_worker());
    }
    grain_app_lib::run(grain_app_lib::CliArgs::default());
}
