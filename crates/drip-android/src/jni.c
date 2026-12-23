// Not a part of the library. `tools/android-library` compiles it to check the numbers in jni.rs.
#include <jni.h>
#include <stddef.h>

#define AT(name, place) \
  _Static_assert(offsetof(struct JNINativeInterface, name) == (place) * sizeof(void*), #name)

AT(FindClass, 6);
AT(ThrowNew, 14);
AT(PushLocalFrame, 19);
AT(PopLocalFrame, 20);
AT(GetObjectClass, 31);
AT(GetMethodID, 33);
AT(CallObjectMethodA, 36);
AT(CallVoidMethodA, 63);
AT(ExceptionCheck, 228);
AT(NewDirectByteBuffer, 229);
AT(GetDirectBufferAddress, 230);
AT(GetDirectBufferCapacity, 231);
_Static_assert(sizeof(jvalue) == 8, "jvalue");
