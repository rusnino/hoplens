//! Errors reach the app as text: flutter_rust_bridge sends an
//! `anyhow::Error` to Dart as its `{:?}` form, which the UI shows.

/// Keeps stack backtraces out of error messages. flutter_rust_bridge's
/// default setup sets `RUST_BACKTRACE=1` so panics carry one; anyhow
/// (from 1.0.77, on stable Rust) then also captures one for every error and
/// prints it under "Stack backtrace:". `RUST_LIB_BACKTRACE` takes precedence
/// for library backtraces only, so panics keep theirs.
pub(crate) fn keep_backtraces_out_of_errors() {
    if std::env::var_os("RUST_LIB_BACKTRACE").is_none() {
        // Called once from `init_app`, before the app starts any work.
        std::env::set_var("RUST_LIB_BACKTRACE", "0");
    }
}

/// The app's start for tests: `RUST_BACKTRACE=1` as flutter_rust_bridge
/// sets it, then [`keep_backtraces_out_of_errors`], once per test process.
/// std decides whether errors capture backtraces when the first one is
/// made, and keeps that, so every test that makes an `anyhow::Error` calls
/// this first; otherwise a test making one in another thread between the
/// two settings would fix "capture" for the whole process.
#[cfg(test)]
pub(crate) fn test_init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::env::set_var("RUST_BACKTRACE", "1");
        std::env::remove_var("RUST_LIB_BACKTRACE");
        keep_backtraces_out_of_errors();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_carry_no_backtrace() {
        test_init();
        let e = anyhow::anyhow!("no route to host").context("ping 192.0.2.1");
        let text = format!("{e:?}");
        assert!(!text.contains("Stack backtrace"), "{text}");
        assert!(text.contains("no route to host"), "{text}");
    }
}
