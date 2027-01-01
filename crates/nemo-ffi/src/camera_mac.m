// The camera of a Mac. See camera.rs.
#import <AVFoundation/AVFoundation.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

/// Who gets the pictures. The same as `Hooks` in camera.rs.
struct Viewer {
    const void *to;
    bool exact;
    bool (*looks)(const void *);
    void (*frame)(const void *, uint32_t, uint32_t, const uint8_t *, const uint8_t *, const uint8_t *,
                  size_t, size_t, size_t);
    bool (*packed)(const void *, const uint8_t *, size_t);
};

enum { ENDED = 0, NO_CAMERA = 1, NOT_ALLOWED = 2, FAILED = 3 };

@interface NemoFrames : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate> {
@public
    const struct Viewer *viewer;
    _Atomic uint64_t count;
}
@end

@implementation NemoFrames
- (void)captureOutput:(AVCaptureOutput *)output
    didOutputSampleBuffer:(CMSampleBufferRef)sample
           fromConnection:(AVCaptureConnection *)connection {
    CVImageBufferRef image = CMSampleBufferGetImageBuffer(sample);
    if (image == NULL || CVPixelBufferGetPlaneCount(image) != 2) return;
    if (CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return;
    const uint8_t *y = CVPixelBufferGetBaseAddressOfPlane(image, 0);
    const uint8_t *colour = CVPixelBufferGetBaseAddressOfPlane(image, 1);
    if (y != NULL && colour != NULL) {
        viewer->frame(viewer->to, (uint32_t)CVPixelBufferGetWidth(image),
                      (uint32_t)CVPixelBufferGetHeight(image), y, colour, colour + 1,
                      CVPixelBufferGetBytesPerRowOfPlane(image, 0),
                      CVPixelBufferGetBytesPerRowOfPlane(image, 1), 2);
        atomic_fetch_add(&count, 1);
    }
    CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
}
@end

/// The user is asked once, and may take any time to answer.
static bool allowed(const struct Viewer *viewer) {
    AVAuthorizationStatus now = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (now == AVAuthorizationStatusNotDetermined) {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo
                                 completionHandler:^(__unused BOOL yes){
                                 }];
        while (now == AVAuthorizationStatusNotDetermined && viewer->looks(viewer->to)) {
            [NSThread sleepForTimeInterval:0.1];
            now = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        }
    }
    return now == AVAuthorizationStatusAuthorized;
}

/// Twenty pictures a second are enough. Not every camera can do that.
static void slow_down(AVCaptureDevice *camera) {
    CMTime every = CMTimeMake(1, 20);
    for (AVFrameRateRange *range in camera.activeFormat.videoSupportedFrameRateRanges) {
        if (range.minFrameRate <= 20 && range.maxFrameRate >= 20 && [camera lockForConfiguration:nil]) {
            camera.activeVideoMinFrameDuration = every;
            camera.activeVideoMaxFrameDuration = every;
            [camera unlockForConfiguration];
            return;
        }
    }
}

int nemo_camera_run(const struct Viewer *viewer) {
    @autoreleasepool {
        if (!viewer->looks(viewer->to)) return ENDED;
        if (!allowed(viewer)) return viewer->looks(viewer->to) ? NOT_ALLOWED : ENDED;
        AVCaptureDevice *camera = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        if (camera == nil) return NO_CAMERA;
        AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:camera error:nil];
        AVCaptureSession *session = [[AVCaptureSession alloc] init];
        AVCaptureVideoDataOutput *output = [[AVCaptureVideoDataOutput alloc] init];
        if (input == nil || ![session canAddInput:input] || ![session canAddOutput:output]) return FAILED;

        NemoFrames *frames = [[NemoFrames alloc] init];
        frames->viewer = viewer;
        dispatch_queue_t queue = dispatch_queue_create("nemo-camera", DISPATCH_QUEUE_SERIAL);
        output.alwaysDiscardsLateVideoFrames = YES;
        output.videoSettings = @{
            (id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        };
        [output setSampleBufferDelegate:frames queue:queue];

        [session beginConfiguration];
        NSArray<AVCaptureSessionPreset> *sizes =
            viewer->exact ? @[ AVCaptureSessionPreset1920x1080, AVCaptureSessionPreset1280x720 ]
                          : @[ AVCaptureSessionPreset640x480 ];
        for (AVCaptureSessionPreset size in sizes) {
            if (![session canSetSessionPreset:size]) continue;
            session.sessionPreset = size;
            break;
        }
        [session addInput:input];
        [session addOutput:output];
        [session commitConfiguration];
        slow_down(camera);
        [session startRunning];

        // A camera that is unplugged, or taken by something else, just stops giving pictures.
        int result = ENDED;
        uint64_t seen = 0;
        int quiet = 0;
        while (viewer->looks(viewer->to)) {
            [NSThread sleepForTimeInterval:0.05];
            uint64_t now = atomic_load(&frames->count);
            quiet = now == seen ? quiet + 1 : 0;
            seen = now;
            if (quiet > 100) {
                result = FAILED;
                break;
            }
        }
        [session stopRunning];
        [output setSampleBufferDelegate:nil queue:NULL];
        // One may still be on its way, and `viewer` is gone after this.
        dispatch_sync(queue, ^{});
        return result;
    }
}
