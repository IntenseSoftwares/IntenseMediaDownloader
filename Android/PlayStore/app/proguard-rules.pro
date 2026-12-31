-keep class org.bouncycastle.** { *; }
-dontwarn org.bouncycastle.**

# Compile-time-only annotations referenced by Tink (via androidx.security:security-crypto)
-dontwarn com.google.errorprone.annotations.CanIgnoreReturnValue
-dontwarn com.google.errorprone.annotations.CheckReturnValue
-dontwarn com.google.errorprone.annotations.Immutable
-dontwarn com.google.errorprone.annotations.RestrictedApi
