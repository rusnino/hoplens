# Called only from native code (JNI), so R8 would remove them as unused.
# rustls-platform-verifier's Kotlin part: Android's trust manager for the
# TLS check (app/rust/src/device_trust.rs).
-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
# Its entry point in this app (PlatformTrust.kt).
-keep class io.github.rusnino.hoplens.PlatformTrust { *; }
