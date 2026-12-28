// SPDX-License-Identifier: GPL-3.0-or-later
#include <jni.h>

JNIEXPORT jstring JNICALL Java_io_github_drazere_apklander_test_Main_processor(JNIEnv* env, jclass main) {
    (void)main;
#if defined(__aarch64__)
    return (*env)->NewStringUTF(env, "arm64");
#elif defined(__arm__)
    return (*env)->NewStringUTF(env, "arm");
#else
    return (*env)->NewStringUTF(env, "x86");
#endif
}
