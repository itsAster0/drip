// Not a part of the library. `tools/android-library` compiles it to check the numbers in jni.rs.
#include <jni.h>
#include <stddef.h>

#define AT(name, place) \
  _Static_assert(offsetof(struct JNINativeInterface, name) == (place) * sizeof(void*), #name)

AT(FindClass, 6);
AT(ThrowNew, 14);
AT(ExceptionClear, 17);
AT(PushLocalFrame, 19);
AT(PopLocalFrame, 20);
AT(NewGlobalRef, 21);
AT(DeleteGlobalRef, 22);
AT(GetObjectClass, 31);
AT(GetMethodID, 33);
AT(CallObjectMethodA, 36);
AT(CallVoidMethodA, 63);
AT(GetJavaVM, 219);
AT(ExceptionCheck, 228);
AT(NewDirectByteBuffer, 229);
AT(GetDirectBufferAddress, 230);
AT(GetDirectBufferCapacity, 231);

#define MACHINE_AT(name, place) \
  _Static_assert(offsetof(struct JNIInvokeInterface, name) == (place) * sizeof(void*), #name)

MACHINE_AT(DetachCurrentThread, 5);
MACHINE_AT(GetEnv, 6);
MACHINE_AT(AttachCurrentThreadAsDaemon, 7);
_Static_assert(JNI_VERSION_1_6 == 0x00010006, "the version");
_Static_assert(sizeof(jvalue) == 8, "jvalue");
_Static_assert(_Alignof(jvalue) == _Alignof(jlong), "jvalue align");
_Static_assert(offsetof(jvalue, l) == 0, "jvalue object");
