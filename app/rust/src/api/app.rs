/// The app version: `app/rust/Cargo.toml`, bumped together with
/// `app/pubspec.yaml` and `core/Cargo.toml` (see CLAUDE.md).
#[flutter_rust_bridge::frb(sync)]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}
