// SPDX-License-Identifier: GPL-3.0-or-later
#include <android/hardware_buffer.h>
#include <android/hardware_buffer_jni.h>
#include <errno.h>
#include <jni.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

JNIEXPORT jint JNICALL Java_Probe_accept(JNIEnv *env, jclass cls, jstring jpath) {
    struct sockaddr_un addr = {.sun_family = AF_UNIX};
    const char *path = (*env)->GetStringUTFChars(env, jpath, NULL);
    strlcpy(addr.sun_path, path, sizeof(addr.sun_path));
    (*env)->ReleaseStringUTFChars(env, jpath, path);

    // SEQPACKET keeps each buffer handle in its own message.
    int server = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (server < 0) return -errno;
    unlink(addr.sun_path);
    if (bind(server, (struct sockaddr *)&addr, sizeof(addr)) || chmod(addr.sun_path, 0666) || listen(server, 1))
        return -errno;
    int fd = accept4(server, NULL, NULL, SOCK_CLOEXEC);
    int result = fd < 0 ? -errno : fd;
    close(server);
    unlink(addr.sun_path);
    return result;
}

JNIEXPORT jlong JNICALL Java_Probe_bufferId(JNIEnv *env, jclass cls, jobject jbuffer) {
    uint64_t id = 0;
    AHardwareBuffer_getId(AHardwareBuffer_fromHardwareBuffer(env, jbuffer), &id);
    return (jlong)id;
}

JNIEXPORT jint JNICALL Java_Probe_send(JNIEnv *env, jclass cls, jint fd, jobject jbuffer) {
    return AHardwareBuffer_sendHandleToUnixSocket(AHardwareBuffer_fromHardwareBuffer(env, jbuffer), fd);
}

JNIEXPORT jlong JNICALL Java_Probe_receiveReleased(JNIEnv *env, jclass cls, jint fd) {
    int64_t id;
    return recv(fd, &id, sizeof(id), 0) == sizeof(id) ? id : -1;
}
