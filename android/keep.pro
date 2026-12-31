# What R8 must leave as it is in every app with Drip, because it's found by its name. A build gives R8 this file, the app's own rules, and those
# that `aapt2 link --proguard` writes for what the manifest names.

# Rust finds these by their names.
-keep class drip.engine.Engine {
  native <methods>;
  private void present(java.nio.ByteBuffer);
  private java.nio.ByteBuffer measure(java.nio.ByteBuffer);
  private void said(java.nio.ByteBuffer);
  private java.nio.ByteBuffer seal(java.nio.ByteBuffer);
  private java.nio.ByteBuffer unseal(java.nio.ByteBuffer);
  private java.nio.ByteBuffer still(java.nio.ByteBuffer);
}
-keep class drip.engine.Updates {
  native <methods>;
  private void lookParts(java.nio.ByteBuffer);
  private void wants(java.nio.ByteBuffer);
  private java.nio.ByteBuffer verify(java.nio.ByteBuffer);
}

# Android restores pending activity results by class name after an update.
-keep class drip.plugin.ActivityReply { public <init>(); }
