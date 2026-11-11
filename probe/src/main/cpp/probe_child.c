/*
 * The process probe's child: a plain native program the app starts from its own library folder.
 * It answers one question: does a separate native process of the app keep the app's access to
 * the display node? It reads only (the driver's info query) and prints what it found.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "fasteink.h"

static void context(char *out, size_t size) {
    out[0] = 0;
    int fd = open("/proc/self/attr/current", O_RDONLY | O_CLOEXEC);
    if (fd < 0) { snprintf(out, size, "unreadable (%s)", strerror(errno)); return; }
    ssize_t n = read(fd, out, size - 1);
    close(fd);
    if (n < 0) n = 0;
    out[n] = 0;
    while (n > 0 && (out[n - 1] == '\n' || out[n - 1] == 0)) out[--n] = 0;
}

static void try_open(const char *path) {
    int fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) printf("child: open %s read-only: errno %d (%s)\n", path, errno, strerror(errno));
    else { printf("child: open %s read-only: OK\n", path); close(fd); }
}

int main(int argc, char **argv) {
    char label[256];
    context(label, sizeof label);
    printf("child: started as its own program, pid %d ppid %d uid %d, args %d\n",
           (int)getpid(), (int)getppid(), (int)getuid(), argc);
    printf("child: selinux context %s\n", label);
    fe_driver driver;
    int error = fe_driver_open_ebc(&driver);
    if (error != 0) {
        printf("child: open /dev/ebc: errno %d (%s)\n", -error, strerror(-error));
    } else {
        char line[512];
        fe_describe(&driver, line, sizeof line);
        printf("child: open /dev/ebc: OK. %s\n", line);
        fe_caps caps = {0, 0, -1};
        int probe = fe_probe(&driver, argc > 1 ? fe_firmware_stamp(argv[1]) : 0, &caps);
        printf("child: layout match %d (0 is yes): %dx%d binary plane %d\n", probe, caps.width, caps.height,
               caps.binary_plane);
        driver.close(driver.ctx);
    }
    try_open("/dev/input/event7");
    fflush(stdout);
    return 0;
}
