fn main() {
    // Embed the app icon when building on Windows. A missing resource compiler must never fail the build.
    #[cfg(windows)]
    {
        let _ = std::panic::catch_unwind(|| {
            embed_resource::compile("app.rc", embed_resource::NONE);
        });
    }
}
