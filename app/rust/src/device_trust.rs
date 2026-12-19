//! This phone's own certificate verifier for the TLS check: `SecTrust` on
//! iOS, Android's `X509TrustManager`, through `rustls-platform-verifier`.
//! Unlike Mozilla's roots it knows the CAs a configuration profile, a
//! device manager or the user installed, so a company CA reads as "trusted
//! by this phone only" instead of "not trusted" (docs/tls.md#in-the-app).
//!
//! Android needs the JVM: `MainActivity` loads this library and calls
//! [`Java_io_github_rusnino_hoplens_PlatformTrust_init`] with the app's
//! context once, before Dart opens the library; the verifier is offered only
//! after that succeeded (the crate panics otherwise). iOS needs nothing.

use std::sync::Arc;

use rustls::client::danger::ServerCertVerifier;

#[cfg(target_os = "android")]
static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The trust every TLS check of the app uses: Mozilla's roots and, where
/// the phone offers it, its own verifier.
pub(crate) fn trust() -> hoplens_tls::Trust {
    match verifier() {
        Some(device) => hoplens_tls::Trust::with_device(device),
        None => hoplens_tls::Trust::load(),
    }
}

/// The platform's verifier, when this phone offers one.
fn verifier() -> Option<Arc<dyn ServerCertVerifier>> {
    if !ready() {
        return None;
    }
    let provider = Arc::new(hoplens_tls::crypto_provider());
    rustls_platform_verifier::Verifier::new(provider)
        .ok()
        .map(|v| Arc::new(v) as Arc<dyn ServerCertVerifier>)
}

#[cfg(target_os = "android")]
fn ready() -> bool {
    READY.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(target_os = "ios")]
fn ready() -> bool {
    true
}

/// Elsewhere (tests and tools on a computer) the TLS check keeps to its own
/// stores.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn ready() -> bool {
    false
}

/// `PlatformTrust.init(context)` in `MainActivity.kt`: hands the JVM and the
/// application context to `rustls-platform-verifier`. True when it took.
///
/// # Safety
///
/// Called by the JVM with a valid `JNIEnv` for this thread and a local
/// reference to a `Context`.
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_rusnino_hoplens_PlatformTrust_init(
    raw_env: *mut jni::sys::JNIEnv,
    _this: jni::sys::jobject,
    context: jni::sys::jobject,
) -> jni::sys::jboolean {
    let mut env = jni::EnvUnowned::from_raw(raw_env);
    let outcome = env
        .with_env(|env| -> Result<(), jni::errors::Error> {
            let context = jni::objects::JObject::from_raw(env, context);
            rustls_platform_verifier::android::init_with_env(env, context)
        })
        .into_outcome();
    let ok = matches!(outcome, jni::Outcome::Ok(()));
    if ok {
        READY.store(true, std::sync::atomic::Ordering::Release);
    }
    ok
}
