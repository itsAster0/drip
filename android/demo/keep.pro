-keep class drip.demo.DemoActivity { <init>(); }
# Rust finds these by their names.
-keep class drip.engine.Engine {
  native <methods>;
  private void present(java.nio.ByteBuffer);
  private java.nio.ByteBuffer measure(java.nio.ByteBuffer);
  private void said(java.nio.ByteBuffer);
  private java.nio.ByteBuffer seal(java.nio.ByteBuffer);
  private java.nio.ByteBuffer unseal(java.nio.ByteBuffer);
}
-keep class drip.engine.Updates {
  native <methods>;
  private void wants(java.nio.ByteBuffer);
  private java.nio.ByteBuffer verify(java.nio.ByteBuffer);
}
-repackageclasses
-allowaccessmodification
-dontwarn org.jetbrains.annotations.**
-dontwarn kotlin.**
# Checks of null that Kotlin adds, for code that calls it from Java.
-assumenosideeffects class kotlin.jvm.internal.Intrinsics { static void check*(...); }

# Android restores pending activity results by class name after an update.
-keep class drip.plugin.ActivityReply { public <init>(); }
