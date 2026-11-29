fn main() {
    #[cfg(feature = "ui")]
    {
        slint_build::compile("ui/overlay.slint").expect("compile Slint overlay UI");
    }
}
