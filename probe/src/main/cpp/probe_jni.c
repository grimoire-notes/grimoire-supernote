/*
 * The probe's native side: the vendored e-ink core's own calls, handed to Kotlin, plus two
 * small read-only checks. No display logic here.
 *
 * Nothing in this file writes to the panel except n_present and n_raw_update, which the app only
 * reaches from a button the owner taps.
 */
#include <jni.h>
#include <android/bitmap.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#include "fasteink.h"

/* The last failure's text, read back by lastError(). The probe calls from one thread. */
static char g_error[256];

static void set_error(fe_error why) {
    snprintf(g_error, sizeof g_error, "%s", why.message ? why.message : strerror(why.errnum));
}

static long long stamp_of(JNIEnv *env, jstring firmware) {
    if (!firmware) return 0;
    const char *build = (*env)->GetStringUTFChars(env, firmware, NULL);
    if (!build) return 0;
    long long result = fe_firmware_stamp(build);
    (*env)->ReleaseStringUTFChars(env, firmware, build);
    return result;
}

/* Locks an RGBA_8888 bitmap; 0 on success. */
static int lock(JNIEnv *env, jobject bitmap, fe_image *out) {
    AndroidBitmapInfo info;
    void *pixels = NULL;
    if (AndroidBitmap_getInfo(env, bitmap, &info) != ANDROID_BITMAP_RESULT_SUCCESS
            || info.format != ANDROID_BITMAP_FORMAT_RGBA_8888
            || AndroidBitmap_lockPixels(env, bitmap, &pixels) != ANDROID_BITMAP_RESULT_SUCCESS) return -1;
    *out = (fe_image){pixels, info.stride, (int)info.width, (int)info.height};
    return 0;
}

/*
 * Opens the display node, asks the driver for its 32 info words and matches them against the
 * core's table of known layouts. A query only: no display write, no setting changed.
 */
static jstring n_describe(JNIEnv *env, jclass clazz, jstring firmware) {
    (void)clazz;
    char out[1024];
    size_t n = 0;
    long long stamp = stamp_of(env, firmware);
    fe_driver driver;
    int error = fe_driver_open_ebc(&driver);
    if (error != 0) {
        snprintf(out, sizeof out, "open /dev/ebc: errno %d (%s)", -error, strerror(-error));
        return (*env)->NewStringUTF(env, out);
    }
    int32_t info[32] = {0};
    int query = driver.query(driver.ctx, info);
    if (query != 0) {
        snprintf(out, sizeof out, "open /dev/ebc: ok\ninfo query: errno %d (%s)", -query, strerror(-query));
    } else {
        n += (size_t)snprintf(out + n, sizeof out - n, "open /dev/ebc: ok\ninfo words:");
        for (int i = 0; i < 32 && n < sizeof out; i++)
            n += (size_t)snprintf(out + n, sizeof out - n, " %d", info[i]);
        if (n < sizeof out)
            n += (size_t)snprintf(out + n, sizeof out - n, "\nbuffer %ux%u stride %d plane bytes %d",
                                  (uint32_t)info[1] & 0xffff, (uint32_t)info[1] >> 16, info[2], info[3]);
        fe_caps caps = {0, 0, -1};
        int probe = fe_probe(&driver, stamp, &caps);
        if (n < sizeof out) {
            if (probe == 0)
                snprintf(out + n, sizeof out - n, "\nknown layout: yes, %dx%d, fast binary plane %d (firmware stamp %lld)",
                         caps.width, caps.height, caps.binary_plane, stamp);
            else
                snprintf(out + n, sizeof out - n, "\nknown layout: NO, probe result %d (%s), firmware stamp %lld",
                         probe, strerror(-probe), stamp);
        }
    }
    driver.close(driver.ctx);
    return (*env)->NewStringUTF(env, out);
}

/* Opens a path and closes it again; 0, or the errno. Reads nothing and writes nothing. */
static jint n_try_open(JNIEnv *env, jclass clazz, jstring path, jboolean write) {
    (void)clazz;
    const char *p = (*env)->GetStringUTFChars(env, path, NULL);
    if (!p) return ENOMEM;
    int fd = open(p, (write == JNI_TRUE ? O_RDWR : O_RDONLY) | O_NONBLOCK | O_CLOEXEC);
    int result = fd < 0 ? errno : 0;
    if (fd >= 0) close(fd);
    (*env)->ReleaseStringUTFChars(env, path, p);
    return result;
}

static jstring n_strerror(JNIEnv *env, jclass clazz, jint errnum) {
    (void)clazz;
    return (*env)->NewStringUTF(env, strerror(errnum));
}

static jstring n_last_error(JNIEnv *env, jclass clazz) {
    (void)clazz;
    return (*env)->NewStringUTF(env, g_error);
}

/* A session over the bitmap's rectangle at (x, y) of the driver buffer; 0 with lastError set. */
static jlong n_open(JNIEnv *env, jclass clazz, jobject background, jint x, jint y, jint mode,
                    jstring firmware) {
    (void)clazz;
    g_error[0] = 0;
    long long stamp = stamp_of(env, firmware);
    fe_driver driver;
    int error = fe_driver_open_ebc(&driver);
    if (error != 0) {
        snprintf(g_error, sizeof g_error, "open /dev/ebc: %s", strerror(-error));
        return 0;
    }
    fe_image image;
    if (lock(env, background, &image) != 0) {
        driver.close(driver.ctx);
        snprintf(g_error, sizeof g_error, "cannot lock the background bitmap");
        return 0;
    }
    fe_error why = {0};
    fe_session *session = fe_open(driver, (fe_mode)mode, stamp, x, y, image, &why);
    AndroidBitmap_unlockPixels(env, background);
    if (!session) { set_error(why); return 0; }
    return (jlong)(intptr_t)session;
}

/* FE_PRESENTED 1, FE_UNCHANGED 0, FE_BUSY -1, FE_FAILED -2 (lastError says why). */
static jint n_present(JNIEnv *env, jclass clazz, jlong handle, jobject bitmap, jint left, jint top,
                      jint right, jint bottom, jboolean force) {
    (void)clazz;
    fe_image image;
    if (!handle || lock(env, bitmap, &image) != 0) {
        snprintf(g_error, sizeof g_error, "invalid session or bitmap");
        return FE_FAILED;
    }
    fe_error why = {0};
    int result = fe_present((fe_session *)(intptr_t)handle, image, left, top, right, bottom,
                            force == JNI_TRUE, &why);
    AndroidBitmap_unlockPixels(env, bitmap);
    if (result == FE_FAILED) set_error(why);
    return result;
}

static void n_close(JNIEnv *env, jclass clazz, jlong handle) {
    (void)env; (void)clazz;
    fe_close((fe_session *)(intptr_t)handle);
}

/*
 * One region update with a driver mode the vendored core does not send (it keeps to 7 and 9): the
 * bitmap's rect goes into the gray plane (plane 0) the way the core writes it, four bits a pixel
 * from the red channel, then one request with `mode` and `flags`. The layout is checked against
 * the core's table first, as the core does. 0, or the errno.
 */
static jint n_raw_update(JNIEnv *env, jclass clazz, jobject bitmap, jint x, jint y, jint left, jint top,
                         jint right, jint bottom, jint mode, jint flags, jstring firmware) {
    (void)clazz;
    long long stamp = stamp_of(env, firmware);
    fe_driver driver;
    int error = fe_driver_open_ebc(&driver);
    if (error != 0) return -error;
    fe_caps caps = {0, 0, -1};
    int32_t info[32] = {0};
    int result = fe_probe(&driver, stamp, &caps);
    if (result == 0) result = driver.query(driver.ctx, info);
    fe_image image;
    if (result == 0 && lock(env, bitmap, &image) != 0) result = -EINVAL;
    else if (result == 0) {
        if (left < 0 || top < 0 || right <= left || bottom <= top || right > image.width || bottom > image.height
                || x < 0 || y < 0 || image.width > caps.width - x || image.height > caps.height - y
                || mode < 0 || mode > 255 || flags < 0 || flags > 255) result = -EINVAL;
        else {
            size_t length = ((size_t)info[3] * 3 + 95) & ~(size_t)63;
            uint8_t *pixels = driver.map(driver.ctx, length);
            if (!pixels) result = errno ? -errno : -ENOMEM;
            else {
                for (int row = top; row < bottom; row++) {
                    const uint8_t *src = (const uint8_t *)image.pixels + (size_t)row * image.pitch + (size_t)left * 4;
                    uint8_t *dst = pixels + (size_t)(row + y) * (size_t)info[2] + (size_t)(left + x);
                    for (int column = left; column < right; column++, src += 4) *dst++ = src[0] >> 4;
                }
                __sync_synchronize();
                fe_update update = {.left = left + x, .top = top + y, .right = right + x, .bottom = bottom + y,
                                    .offset = 0, .mode = (uint8_t)mode, .flags = (uint8_t)flags};
                result = driver.update(driver.ctx, &update);
                driver.unmap(driver.ctx, pixels, length);
            }
        }
        AndroidBitmap_unlockPixels(env, bitmap);
    }
    driver.close(driver.ctx);
    return result < 0 ? -result : 0;
}

/*
 * Forks without exec, as the core's background workers do, and has the child open the display
 * node and ask for its info words. The child reports through a pipe and leaves with _exit. A
 * query only. Tells whether a forked child of the app's process is usable at all.
 */
static jstring n_fork_probe(JNIEnv *env, jclass clazz) {
    (void)clazz;
    char out[768];
    int fds[2];
    if (pipe(fds) != 0) {
        snprintf(out, sizeof out, "fork probe: pipe: %s", strerror(errno));
        return (*env)->NewStringUTF(env, out);
    }
    pid_t pid = fork();
    if (pid < 0) {
        snprintf(out, sizeof out, "fork probe: fork: %s", strerror(errno));
        close(fds[0]); close(fds[1]);
        return (*env)->NewStringUTF(env, out);
    }
    if (pid == 0) {
        // The child: only this thread exists here. Plain libc calls, then _exit.
        close(fds[0]);
        char line[512];
        fe_driver driver;
        int error = fe_driver_open_ebc(&driver);
        if (error != 0) snprintf(line, sizeof line, "forked child pid %d: open /dev/ebc: errno %d (%s)",
                                 (int)getpid(), -error, strerror(-error));
        else {
            char info[384];
            fe_describe(&driver, info, sizeof info);
            driver.close(driver.ctx);
            snprintf(line, sizeof line, "forked child pid %d: open /dev/ebc: OK. %s", (int)getpid(), info);
        }
        ssize_t ignored = write(fds[1], line, strlen(line));
        (void)ignored;
        _exit(0);
    }
    close(fds[1]);
    size_t n = 0;
    for (;;) {
        ssize_t got = read(fds[0], out + n, sizeof out - 1 - n);
        if (got < 0 && errno == EINTR) continue;
        if (got <= 0) break;
        n += (size_t)got;
        if (n >= sizeof out - 1) break;
    }
    out[n] = 0;
    close(fds[0]);
    int status = 0;
    while (waitpid(pid, &status, 0) < 0 && errno == EINTR) { }
    size_t used = strlen(out);
    snprintf(out + used, sizeof out - used, "%s(wait status %d, exited %d, code %d)", used ? " " : "no answer ",
             status, WIFEXITED(status) ? 1 : 0, WIFEXITED(status) ? WEXITSTATUS(status) : -1);
    return (*env)->NewStringUTF(env, out);
}

static const JNINativeMethod METHODS[] = {
    {"describe", "(Ljava/lang/String;)Ljava/lang/String;", (void *)n_describe},
    {"tryOpen", "(Ljava/lang/String;Z)I", (void *)n_try_open},
    {"strerror", "(I)Ljava/lang/String;", (void *)n_strerror},
    {"lastError", "()Ljava/lang/String;", (void *)n_last_error},
    {"open", "(Landroid/graphics/Bitmap;IIILjava/lang/String;)J", (void *)n_open},
    {"present", "(JLandroid/graphics/Bitmap;IIIIZ)I", (void *)n_present},
    {"close", "(J)V", (void *)n_close},
    {"rawUpdate", "(Landroid/graphics/Bitmap;IIIIIIIILjava/lang/String;)I", (void *)n_raw_update},
    {"forkProbe", "()Ljava/lang/String;", (void *)n_fork_probe},
};

JNIEXPORT jint JNI_OnLoad(JavaVM *vm, void *reserved) {
    (void)reserved;
    JNIEnv *env = NULL;
    if ((*vm)->GetEnv(vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) return JNI_ERR;
    jclass type = (*env)->FindClass(env, "io/github/ganten1998/grimoire/probe/Native");
    if (!type) return JNI_ERR;
    if ((*env)->RegisterNatives(env, type, METHODS, sizeof METHODS / sizeof *METHODS) != JNI_OK)
        return JNI_ERR;
    return JNI_VERSION_1_6;
}
