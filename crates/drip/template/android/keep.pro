# Rules for R8, which leaves out of the APK what the app never uses. Drip brings its own rules, and `android/build` adds those for the manifest.
# A class of yours, or of a library, that something finds by its name needs one here, such as
#   -keep class com.example.Found { <init>(); }

# The names stay, so that an error in the log of a phone can be read.
-dontobfuscate
-keepattributes SourceFile,LineNumberTable
-allowaccessmodification
-dontwarn org.jetbrains.annotations.**
-dontwarn kotlin.**
