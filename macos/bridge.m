// The system folder picker and cancellable child-process handles live on
// the main thread. The child is the same Blood binary running --sync/--preview.
#import <AppKit/AppKit.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>

// Release bundles carry their own libusb and OpenSSL. Configure only the
// worker so Finder launches and command-line previews use the same runtime.
void android_runtime(void) {
    @autoreleasepool {
        NSBundle *bundle = NSBundle.mainBundle;
        NSString *lib = bundle.privateFrameworksPath;
        NSString *bin = bundle.executablePath.stringByDeletingLastPathComponent;
        if (!lib || ![NSFileManager.defaultManager fileExistsAtPath:[bin stringByAppendingPathComponent:@"openssl"]]) return;
        setenv("ADBC_LIBUSB_PATH", [lib stringByAppendingPathComponent:@"libusb-1.0.dylib"].fileSystemRepresentation, 1);
        setenv("ADBC_LIBSSL_PATH", [lib stringByAppendingPathComponent:@"libssl.dylib"].fileSystemRepresentation, 1);
        setenv("OPENSSL_CONF", "/dev/null", 1);
        setenv("PATH", [bin stringByAppendingString:@":/usr/bin:/bin"].fileSystemRepresentation, 1);
    }
}

static NSTask *worker;
static NSFileHandle *progress;

// Keep these aligned with worker_result() in app/window.blood.
enum {
    WORKER_SUCCESS = -1,
    WORKER_FAILED = -2,
    WORKER_USB_BUSY = -3,
    WORKER_INTERRUPTED = -4,
};

int32_t android_choose(char *out, size_t capacity) {
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseDirectories = YES;
        panel.canChooseFiles = NO;
        panel.allowsMultipleSelection = NO;
        panel.prompt = @"Choose";
        if ([panel runModal] != NSModalResponseOK) return 0;
        const char *path = panel.URL.fileSystemRepresentation;
        size_t n = strlen(path);
        if (n > capacity) return -1;
        memcpy(out, path, n);
        return (int32_t)n;
    }
}

int32_t android_start(const char *bytes, size_t length, int32_t preview, int32_t retry) {
    @autoreleasepool {
        if (worker) return -1;
        NSTask *task = [NSTask new];
        task.executableURL = NSBundle.mainBundle.executableURL;
        NSString *settings = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        NSString *mode = preview ? @"--preview" : @"--sync";
        if (retry) mode = preview ? @"--retry-preview" : @"--retry-sync";
        task.arguments = @[mode, settings];
        NSPipe *pipe = [NSPipe pipe];
        task.standardOutput = pipe;
        int fd = pipe.fileHandleForReading.fileDescriptor;
        if (fcntl(fd, F_SETFL, O_NONBLOCK) < 0 || ![task launchAndReturnError:NULL]) return -1;
        worker = task;
        progress = pipe.fileHandleForReading;
        return 0;
    }
}

// Positive values are bytes, zero means still running, negative means exited.
int32_t android_poll(char *out, size_t capacity) {
    if (!worker) return WORKER_INTERRUPTED;
    ssize_t n = read(progress.fileDescriptor, out, capacity);
    if (n > 0) return (int32_t)n;
    // The worker can write its last line and exit between read and isRunning.
    // Don't discard unread bytes on EAGAIN. Wait for EOF and the exit status.
    if (n < 0 && (errno == EAGAIN || errno == EINTR)) return 0;
    if (worker.running) return 0;
    int32_t code = WORKER_INTERRUPTED; // interrupted, unreadable pipe or unexpected exit
    if (n == 0 && worker.terminationReason == NSTaskTerminationReasonExit) {
        switch (worker.terminationStatus) {
            case 0: code = WORKER_SUCCESS; break;
            case 1: code = WORKER_FAILED; break;
            case 3: code = WORKER_USB_BUSY; break;
        }
    }
    [progress closeFile];
    progress = nil;
    worker = nil;
    return code;
}

void android_cancel(void) {
    if (worker.running) {
        [worker terminate];
        [worker waitUntilExit];
    }
    [progress closeFile];
    progress = nil;
    worker = nil;
}
