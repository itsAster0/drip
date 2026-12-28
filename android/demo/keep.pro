-keep class drip.demo.DemoActivity { <init>(); }
-repackageclasses
-allowaccessmodification
-dontwarn org.jetbrains.annotations.**
-dontwarn kotlin.**
# Checks of null that Kotlin adds, for code that calls it from Java.
-assumenosideeffects class kotlin.jvm.internal.Intrinsics { static void check*(...); }
