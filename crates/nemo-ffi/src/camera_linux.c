// The camera of a computer with Linux. See camera.rs.
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

typedef bool (*GoesOn)(void *);
typedef void (*Frame)(void *, uint32_t, uint32_t, const uint8_t *, const uint8_t *, const uint8_t *,
                      size_t, size_t, size_t);

enum { ENDED = 0, NO_CAMERA = 1, NOT_ALLOWED = 2, FAILED = 3 };
enum { BUFFERS = 4, DEVICES = 16 };

static int ask(int fd, unsigned long what, void *with) {
    int said;
    do {
        said = ioctl(fd, what, with);
    } while (said < 0 && errno == EINTR);
    return said;
}

/// The first camera that gives plain pictures. What it says about itself is left in `format`.
static int open_camera(struct v4l2_format *format, int *why) {
    *why = NO_CAMERA;
    for (int i = 0; i < DEVICES; i++) {
        char path[24];
        snprintf(path, sizeof path, "/dev/video%d", i);
        int fd = open(path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
        if (fd < 0) {
            if (errno == EACCES || errno == EPERM) *why = NOT_ALLOWED;
            if (errno == EBUSY) *why = FAILED;
            continue;
        }
        struct v4l2_capability can;
        memset(&can, 0, sizeof can);
        memset(format, 0, sizeof *format);
        format->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        format->fmt.pix.width = 640;
        format->fmt.pix.height = 480;
        format->fmt.pix.pixelformat = V4L2_PIX_FMT_YUYV;
        format->fmt.pix.field = V4L2_FIELD_ANY;
        uint32_t needs = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING;
        if (ask(fd, VIDIOC_QUERYCAP, &can) == 0 && (can.device_caps & needs) == needs) {
            if (ask(fd, VIDIOC_S_FMT, format) < 0) {
                if (errno == EBUSY) *why = FAILED;
            } else if (format->fmt.pix.pixelformat == V4L2_PIX_FMT_YUYV && format->fmt.pix.width >= 2 &&
                       format->fmt.pix.height >= 2 &&
                       format->fmt.pix.bytesperline >= format->fmt.pix.width / 2 * 4) {
                return fd;
            }
        }
        close(fd);
    }
    return -1;
}

/// From what a camera uses, 16 to 235 and 16 to 240, to 0 to 255.
static void fill_tables(uint8_t *bright, uint8_t *colour, bool full) {
    for (int i = 0; i < 256; i++) {
        int y = full ? i : ((i - 16) * 255 + 109) / 219;
        int c = full ? i : 128 + ((i - 128) * 255) / 224;
        bright[i] = (uint8_t)(y < 0 ? 0 : y > 255 ? 255 : y);
        colour[i] = (uint8_t)(c < 0 ? 0 : c > 255 ? 255 : c);
    }
}

/// Two pixels share a colour in a row already. Every second row is left out, too.
static void split(const uint8_t *from, size_t stride, uint32_t width, uint32_t height, uint8_t *y,
                  uint8_t *u, uint8_t *v, const uint8_t *bright, const uint8_t *colour) {
    for (uint32_t row = 0; row < height; row++) {
        const uint8_t *in = from + row * stride;
        for (uint32_t x = 0; x < width; x++) *y++ = bright[in[x * 2]];
        if (row % 2) continue;
        for (uint32_t x = 0; x < width / 2; x++) {
            *u++ = colour[in[x * 4 + 1]];
            *v++ = colour[in[x * 4 + 3]];
        }
    }
}

int nemo_camera_run(void *to, GoesOn goes_on, Frame frame) {
    if (!goes_on(to)) return ENDED;
    struct v4l2_format format;
    int why;
    int fd = open_camera(&format, &why);
    if (fd < 0) return why;

    uint32_t width = format.fmt.pix.width & ~1u, height = format.fmt.pix.height & ~1u;
    size_t stride = format.fmt.pix.bytesperline;
    uint8_t bright[256], colour[256];
    fill_tables(bright, colour, format.fmt.pix.quantization == V4L2_QUANTIZATION_FULL_RANGE);

    struct v4l2_streamparm speed;
    memset(&speed, 0, sizeof speed);
    speed.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    speed.parm.capture.timeperframe.numerator = 1;
    speed.parm.capture.timeperframe.denominator = 20;
    ask(fd, VIDIOC_S_PARM, &speed); // Not every camera can change it.

    int result = FAILED;
    void *mapped[BUFFERS];
    size_t sizes[BUFFERS];
    uint32_t count = 0;
    size_t pixels = (size_t)width * height;
    uint8_t *planes = malloc(pixels + pixels / 2);
    struct v4l2_requestbuffers want;
    memset(&want, 0, sizeof want);
    want.count = BUFFERS;
    want.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    want.memory = V4L2_MEMORY_MMAP;
    bool ready = planes != NULL && ask(fd, VIDIOC_REQBUFS, &want) == 0 && want.count > 0;
    for (uint32_t i = 0; ready && i < want.count && i < BUFFERS; i++) {
        struct v4l2_buffer buffer;
        memset(&buffer, 0, sizeof buffer);
        buffer.type = want.type;
        buffer.memory = want.memory;
        buffer.index = i;
        ready = ask(fd, VIDIOC_QUERYBUF, &buffer) == 0;
        if (!ready) break;
        void *at = mmap(NULL, buffer.length, PROT_READ | PROT_WRITE, MAP_SHARED, fd, buffer.m.offset);
        ready = at != MAP_FAILED;
        if (!ready) break;
        mapped[count] = at;
        sizes[count++] = buffer.length;
        ready = ask(fd, VIDIOC_QBUF, &buffer) == 0;
    }
    int type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    ready = ready && ask(fd, VIDIOC_STREAMON, &type) == 0;

    // A camera that is unplugged gives an error, or nothing more.
    for (int quiet = 0; ready && quiet < 50;) {
        if (!goes_on(to)) {
            result = ENDED;
            break;
        }
        struct pollfd wait = {.fd = fd, .events = POLLIN};
        int woken = poll(&wait, 1, 100);
        if (woken < 0 && errno != EINTR) break;
        if (woken <= 0) {
            quiet++;
            continue;
        }
        struct v4l2_buffer buffer;
        memset(&buffer, 0, sizeof buffer);
        buffer.type = want.type;
        buffer.memory = want.memory;
        if (ask(fd, VIDIOC_DQBUF, &buffer) < 0) {
            if (errno != EAGAIN && errno != EIO) break;
            quiet++;
            usleep(20000);
            continue;
        }
        if (buffer.index < count && !(buffer.flags & V4L2_BUF_FLAG_ERROR) &&
            buffer.bytesused >= stride * height && sizes[buffer.index] >= stride * height) {
            uint8_t *u = planes + pixels, *v = u + pixels / 4;
            split(mapped[buffer.index], stride, width, height, planes, u, v, bright, colour);
            frame(to, width, height, planes, u, v, width, width / 2, 1);
            quiet = 0;
        } else {
            quiet++;
        }
        if (ask(fd, VIDIOC_QBUF, &buffer) < 0) break;
    }
    ask(fd, VIDIOC_STREAMOFF, &type);
    for (uint32_t i = 0; i < count; i++) munmap(mapped[i], sizes[i]);
    free(planes);
    close(fd);
    return result;
}
