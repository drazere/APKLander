// SPDX-License-Identifier: GPL-3.0-or-later
#include <android/hardware_buffer.h>
#include <android/hardware_buffer_jni.h>
#include <dlfcn.h>
#include <errno.h>
#include <jni.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <vector>

#define EXPORT(result, name) \
    extern "C" JNIEXPORT result JNICALL Java_io_github_drazere_apklander_bridge_Native_##name

namespace {

constexpr int kMaxPlanes = 4;
constexpr uint32_t kNewBuffer = 3;

struct Layout {
    uint32_t fourcc = 0;
    uint64_t modifier = 0;
    int planes = 0;
    uint32_t offsets[kMaxPlanes] = {};
    uint32_t strides[kMaxPlanes] = {};
    int fds[kMaxPlanes] = {};
};

// From system/core's cutils/native_handle.h, which the NDK doesn't ship.
struct NativeHandle {
    int version;
    int fd_count;
    int int_count;
    int data[];
};

// Reads how a buffer is laid out in memory from the handle of Waydroid's allocator, minigbm. Android 13 has
// no public way to ask for this, so this function is the only place that knows about minigbm.
//
// After the file descriptors, its handle holds strides[4], offsets[4], sizes[4], id, width, height, the
// format, tiling, and the 64-bit modifier. Some versions put unused file descriptor slots before that, so
// the format is searched for, and everything is checked against what Android itself reports.
bool ReadLayout(const AHardwareBuffer* buffer, Layout* layout) {
    using GetHandle = const NativeHandle* (*)(const AHardwareBuffer*);
    static const auto get_handle =
        reinterpret_cast<GetHandle>(dlsym(RTLD_DEFAULT, "AHardwareBuffer_getNativeHandle"));
    const NativeHandle* handle = get_handle ? get_handle(buffer) : nullptr;
    if (!handle) return false;

    AHardwareBuffer_Desc desc;
    AHardwareBuffer_describe(buffer, &desc);
    const auto* ints = reinterpret_cast<const uint32_t*>(handle->data + handle->fd_count);
    constexpr int kBeforeFormat = 3 * kMaxPlanes + 3;
    for (int i = kBeforeFormat; i + 3 < handle->int_count; ++i) {
        constexpr uint32_t kAbgr8888 = 'A' | 'B' << 8 | '2' << 16 | '4' << 24;
        const uint32_t* start = ints + i - kBeforeFormat;
        if (ints[i] != kAbgr8888 || ints[i - 2] != desc.width || ints[i - 1] != desc.height ||
            start[0] != desc.stride * 4)
            continue;
        layout->fourcc = ints[i];
        layout->modifier = ints[i + 2] | static_cast<uint64_t>(ints[i + 3]) << 32;
        for (int p = 0; p < kMaxPlanes && p < handle->fd_count && start[p]; ++p) {
            layout->strides[p] = start[p];
            layout->offsets[p] = start[kMaxPlanes + p];
            layout->fds[p] = handle->data[p];
            layout->planes = p + 1;
        }
        return true;
    }
    return false;
}

int Result(ssize_t result) { return result < 0 ? -errno : static_cast<int>(result); }

int SendWithFds(int socket, const void* message, size_t length, const int* fds, int count) {
    iovec data = {const_cast<void*>(message), length};
    alignas(cmsghdr) char control[CMSG_SPACE(sizeof(int) * kMaxPlanes)] = {};
    msghdr header = {};
    header.msg_iov = &data;
    header.msg_iovlen = 1;
    header.msg_control = control;
    header.msg_controllen = CMSG_SPACE(sizeof(int) * count);
    cmsghdr* attached = CMSG_FIRSTHDR(&header);
    attached->cmsg_level = SOL_SOCKET;
    attached->cmsg_type = SCM_RIGHTS;
    attached->cmsg_len = CMSG_LEN(sizeof(int) * count);
    memcpy(CMSG_DATA(attached), fds, sizeof(int) * count);
    return Result(sendmsg(socket, &header, MSG_NOSIGNAL));
}

}  // namespace

EXPORT(jint, listen)(JNIEnv* env, jclass, jstring jpath) {
    sockaddr_un address = {};
    address.sun_family = AF_UNIX;
    const char* path = env->GetStringUTFChars(jpath, nullptr);
    size_t length = strlcpy(address.sun_path, path, sizeof(address.sun_path));
    env->ReleaseStringUTFChars(jpath, path);
    if (length >= sizeof(address.sun_path)) return -ENAMETOOLONG;

    int server = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (server < 0) return -errno;
    unlink(address.sun_path);
    // Anyone may connect as far as the file is concerned. accept() checks who it is.
    if (bind(server, reinterpret_cast<sockaddr*>(&address), sizeof(address)) || chmod(address.sun_path, 0666) ||
        listen(server, 1)) {
        int error = -errno;
        close(server);
        return error;
    }
    return server;
}

EXPORT(jint, accept)(JNIEnv*, jclass, jint server, jint uid) {
    while (true) {
        int client = accept4(server, nullptr, nullptr, SOCK_CLOEXEC);
        if (client < 0) return -errno;
        ucred peer;
        socklen_t size = sizeof(peer);
        if (!getsockopt(client, SOL_SOCKET, SO_PEERCRED, &peer, &size) && peer.uid == static_cast<uid_t>(uid))
            return client;
        close(client);
    }
}

EXPORT(jint, receive)(JNIEnv* env, jclass, jint fd, jobject buffer, jintArray jfile) {
    iovec data = {env->GetDirectBufferAddress(buffer), static_cast<size_t>(env->GetDirectBufferCapacity(buffer))};
    alignas(cmsghdr) char control[CMSG_SPACE(sizeof(int))];
    msghdr header = {};
    header.msg_iov = &data;
    header.msg_iovlen = 1;
    header.msg_control = control;
    header.msg_controllen = sizeof(control);
    int length = Result(recvmsg(fd, &header, MSG_CMSG_CLOEXEC));

    jint file = -1;
    for (cmsghdr* attached = length < 0 ? nullptr : CMSG_FIRSTHDR(&header); attached;
         attached = CMSG_NXTHDR(&header, attached)) {
        if (attached->cmsg_level != SOL_SOCKET || attached->cmsg_type != SCM_RIGHTS) continue;
        // The space is rounded up, so a second one can fit.
        for (size_t at = 0; at + sizeof(int) <= attached->cmsg_len - CMSG_LEN(0); at += sizeof(int)) {
            int received;
            memcpy(&received, CMSG_DATA(attached) + at, sizeof(int));
            if (file < 0) file = received;
            else close(received);
        }
    }
    env->SetIntArrayRegion(jfile, 0, 1, &file);
    return length;
}

EXPORT(jint, send)(JNIEnv* env, jclass, jint fd, jobject buffer, jint length) {
    return Result(send(fd, env->GetDirectBufferAddress(buffer), length, MSG_NOSIGNAL));
}

EXPORT(jlong, bufferId)(JNIEnv* env, jclass, jobject jbuffer) {
    uint64_t id = 0;
    AHardwareBuffer_getId(AHardwareBuffer_fromHardwareBuffer(env, jbuffer), &id);
    return static_cast<jlong>(id);
}

EXPORT(jint, announceBuffer)(JNIEnv* env, jclass, jint fd, jint window, jobject jbuffer) {
    const AHardwareBuffer* buffer = AHardwareBuffer_fromHardwareBuffer(env, jbuffer);
    Layout layout;
    if (!ReadLayout(buffer, &layout)) return -ENOTSUP;

    AHardwareBuffer_Desc desc;
    AHardwareBuffer_describe(buffer, &desc);
    uint64_t id = 0;
    AHardwareBuffer_getId(buffer, &id);

    std::vector<uint32_t> message = {
        kNewBuffer, static_cast<uint32_t>(window),
        static_cast<uint32_t>(id), static_cast<uint32_t>(id >> 32),
        desc.width, desc.height, layout.fourcc,
        static_cast<uint32_t>(layout.modifier), static_cast<uint32_t>(layout.modifier >> 32),
        static_cast<uint32_t>(layout.planes),
    };
    for (int p = 0; p < layout.planes; ++p) {
        message.push_back(layout.offsets[p]);
        message.push_back(layout.strides[p]);
    }

    return SendWithFds(fd, message.data(), message.size() * sizeof(uint32_t), layout.fds, layout.planes);
}

EXPORT(jint, sendWithFile)(JNIEnv* env, jclass, jint fd, jobject buffer, jint length, jbyteArray contents) {
    int file = memfd_create("apklander", MFD_CLOEXEC);
    if (file < 0) return -errno;
    jbyte* bytes = env->GetByteArrayElements(contents, nullptr);
    jsize size = env->GetArrayLength(contents);
    ssize_t written = write(file, bytes, size);
    int result = written < 0 ? -errno
        : written < size     ? -ENOSPC
                             : SendWithFds(fd, env->GetDirectBufferAddress(buffer), length, &file, 1);
    env->ReleaseByteArrayElements(contents, bytes, JNI_ABORT);
    close(file);
    return result;
}

EXPORT(void, close)(JNIEnv*, jclass, jint fd) { close(fd); }
