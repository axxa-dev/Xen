// Runs a program on a macOS desktop and watches it: what a probe needs and a remote shell is too slow for.
// `bench/macos/windows.py` sends it to the guest, builds it there and speaks to it. Of the screen it sees the windows of
// the programs it is told of, and those of what they started: the rest of the desktop is a person's.
//
// usage: eye PROGRAM ARGUMENTS...
//        eye picture WIDTH HEIGHT PID...   that much of the screen from its upper left corner, as a PNG on its standard
//                                          output with a pixel to a point
//        eye woken PID                     how often the threads of a program were given a processor so far
//
// Everything it says is a line that begins with a letter and the milliseconds since it started:
//   o LINE   the program said this on its standard output     e LINE   on its standard error
//   f        the program named a frame it presented           x STATUS the program ended
//   a ANSWER the answer to a command, in order                w ANSWER what a `watch` saw
// It is told, a command to a line:
//   tell LINE            hand the program this line on its standard input
//   screen               the size of the main screen, in points
//   windows              the windows of the program on the screen, the one in front first, as JSON
//   colour X Y           the colour of a pixel of the screen
//   bounds X Y W H C     where an area has a colour: the first and the last column and row of it, from the corner of the
//                        area, and how much of what lies between them has it
//   keep NAME X Y W H    remember an area of the screen
//   apart NAME X Y W H   how much of an area is not what was remembered, from 0 to 1
//   watch OLD NEW X Y W H  look at an area until more than half of it is not OLD any more: when that was, and how much
//                        of it was not NEW by then
//   steady               look at the page of the program's window from when it is there until the program ends: how often,
//                        the longest between two looks in milliseconds, how many looks showed something else than the one
//                        before, and how far any of them was from the last one, in levels of a colour and in pixels
//   spent                the program's own time at work so far, in milliseconds
//   cursor               the shape the pointer has: arrow, beam, hand, across, down or other
//   typed [LAYOUT]       the layout or the input method keys are typed with; with a name that one is, from now on
//   dark [0|1]           whether the person chose that programs are dark; with a number that is chosen
//   end                  end the program and stop
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <dlfcn.h>
#include <libproc.h>
#include <mach/mach_time.h>
#include <pthread.h>
#include <signal.h>

static pthread_mutex_t mouth = PTHREAD_MUTEX_INITIALIZER;
static NSMutableDictionary<NSString *, NSData *> *kept;
static NSTask *program;

static double now(void) {
    static uint64_t start;
    static mach_timebase_info_data_t unit;
    if (!start) {
        mach_timebase_info(&unit);
        start = mach_absolute_time();
    }
    return (double)(mach_absolute_time() - start) * unit.numer / unit.denom / 1e6;
}

static void say(char kind, double at, NSString *what) {
    pthread_mutex_lock(&mouth);
    printf("%c %.2f %s\n", kind, at, what.UTF8String);
    fflush(stdout);
    pthread_mutex_unlock(&mouth);
}

/// Whether a process is one of these programs or was started by one.
static BOOL theirs(NSNumber *process, NSArray<NSNumber *> *programs) {
    struct proc_bsdinfo of;
    return [programs containsObject:process] ||
           (proc_pidinfo(process.intValue, PROC_PIDTBSDINFO, 0, &of, sizeof of) == sizeof of &&
            [programs containsObject:@(of.pbi_ppid)]);
}

/// An area of the screen with the windows of these programs in it. Where somebody else's lies over one of them there is a
/// hole, so that nobody takes it for a place to press.
static CGImageRef picture(CGRect area, NSArray<NSNumber *> *programs) {
    NSArray<NSDictionary *> *all =
        CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    CFMutableArrayRef numbers = CFArrayCreateMutable(NULL, 0, NULL);
    for (NSDictionary *one in all)
        if (theirs(one[(id)kCGWindowOwnerPID], programs))
            CFArrayAppendValue(numbers, (const void *)[one[(id)kCGWindowNumber] unsignedLongValue]);
    BOOL none = !CFArrayGetCount(numbers);
    CGImageRef seen =
        none ? NULL : CGWindowListCreateImageFromArray(area, numbers, kCGWindowImageNominalResolution);
    CFRelease(numbers);
    if (!seen && !none) return NULL;

    size_t width = none ? area.size.width : CGImageGetWidth(seen);
    size_t height = none ? area.size.height : CGImageGetHeight(seen);
    // In the space of the picture itself: its numbers are the ones a program painted.
    CGColorSpaceRef space = none ? CGColorSpaceCreateDeviceRGB() : CGColorSpaceRetain(CGImageGetColorSpace(seen));
    CGContextRef into = CGBitmapContextCreate(NULL, width, height, 8, 0, space, kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    if (seen) CGContextDrawImage(into, CGRectMake(0, 0, width, height), seen);
    CGImageRelease(seen);

    // As windows are listed: in points down from the upper left corner, and the one in front first.
    CGContextTranslateCTM(into, 0, height);
    CGContextScaleCTM(into, width / area.size.width, -(height / area.size.height));
    CGContextTranslateCTM(into, -area.origin.x, -area.origin.y);
    for (NSDictionary *one in all) {
        CGRect at;
        CGRectMakeWithDictionaryRepresentation((CFDictionaryRef)one[(id)kCGWindowBounds], &at);
        int level = [one[(id)kCGWindowLayer] intValue];
        if (theirs(one[(id)kCGWindowOwnerPID], programs)) {
            // What lies behind it takes nothing away from it.
            CGContextAddRect(into, area);
            CGContextAddRect(into, at);
            CGContextEOClip(into);
        } else if (level >= kCGNormalWindowLevel && level < kCGDockWindowLevel && [one[(id)kCGWindowAlpha] doubleValue] > 0) {
            // The Dock has a window as large as the screen, of which little is seen; so has the menu bar above it.
            CGContextClearRect(into, at);
        }
    }
    CGImageRef image = CGBitmapContextCreateImage(into);
    CGContextRelease(into);
    return image;
}

/// The pixels of a picture, a row after another. The picture is let go.
static NSData *raw(CGImageRef image) {
    if (!image) return nil;
    size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
    NSMutableData *pixels = [NSMutableData dataWithLength:width * height * 4];
    // In the space of the picture itself: its numbers are the ones a program painted.
    CGColorSpaceRef space = CGImageGetColorSpace(image);
    CGContextRef into = CGBitmapContextCreate(pixels.mutableBytes, width, height, 8, width * 4, space,
                                              kCGImageAlphaNoneSkipFirst | kCGBitmapByteOrder32Little);
    CGContextDrawImage(into, CGRectMake(0, 0, width, height), image);
    CGContextRelease(into);
    CGImageRelease(image);
    return pixels;
}

/// Those of an area of the program's windows.
static NSData *look(CGRect area) {
    return raw(picture(area, @[ @(program.processIdentifier) ]));
}

/// How much of two pictures differs. Something faint over them is no difference.
static double apart(NSData *one, NSData *other) {
    if (!one || one.length != other.length || !one.length) return 1;
    const uint8_t *a = one.bytes, *b = other.bytes;
    size_t differ = 0, count = one.length / 4;
    for (size_t at = 0; at < count; at++, a += 4, b += 4)
        differ += abs(a[0] - b[0]) > 12 || abs(a[1] - b[1]) > 12 || abs(a[2] - b[2]) > 12;
    return (double)differ / count;
}

static NSString *bounds(CGRect area, unsigned colour) {
    NSData *pixels = look(area);
    size_t width = area.size.width, height = width ? pixels.length / 4 / width : 0;
    size_t left = width, top = height, right = 0, bottom = 0, count = 0;
    const uint8_t *of = pixels.bytes;
    for (size_t at = 0; at < width * height; at++, of += 4) {
        int red = of[2] - (int)(colour >> 16 & 255), green = of[1] - (int)(colour >> 8 & 255), blue = of[0] - (int)(colour & 255);
        if (abs(red) > 12 || abs(green) > 12 || abs(blue) > 12) continue;
        size_t x = at % width, y = at / width;
        left = MIN(left, x), top = MIN(top, y), right = MAX(right, x + 1), bottom = MAX(bottom, y + 1);
        count++;
    }
    double between = count ? (double)(right - left) * (bottom - top) : 1;
    return [NSString stringWithFormat:@"%zu %zu %zu %zu %.4f", left, top, right, bottom, count / between];
}

/// What the system knows of the windows the program has on the screen, the one in front first.
static NSArray<NSDictionary *> *shown(void) {
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    NSPredicate *its = [NSPredicate predicateWithFormat:@"%K == %d", (id)kCGWindowOwnerPID, program.processIdentifier];
    return [CFBridgingRelease(list) filteredArrayUsingPredicate:its];
}

static CGRect stands(NSDictionary *window) {
    CGRect at = CGRectNull;
    CGRectMakeWithDictionaryRepresentation((CFDictionaryRef)window[(id)kCGWindowBounds], &at);
    return at;
}

static NSString *windows(void) {
    NSMutableArray *found = [NSMutableArray array];
    for (NSDictionary *one in shown()) {
        CGRect at = stands(one);
        [found addObject:@{
            @"title" : one[(id)kCGWindowName] ?: @"",
            @"at" : @[ @(at.origin.x), @(at.origin.y), @(at.size.width), @(at.size.height) ],
            @"alpha" : one[(id)kCGWindowAlpha] ?: @1,
            @"layer" : one[(id)kCGWindowLayer] ?: @0,
        }];
    }
    NSData *json = [NSJSONSerialization dataWithJSONObject:found options:0 error:nil];
    return [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
}

static NSString *steady(void) {
    NSMutableArray<NSData *> *seen = [NSMutableArray array];
    CGRect page = CGRectNull;
    double last = 0, longest = 0;
    int looks = 0;
    while (program.running) {
        @autoreleasepool {
            NSDictionary *window = shown().firstObject;
            if (!window) continue;
            if (CGRectIsNull(page)) {
                // Without the title bar, and without the round corners, which show what is behind.
                page = CGRectInset(stands(window), 28, 28);
                last = now();
            }
            CGWindowID number = [window[(id)kCGWindowNumber] unsignedIntValue];
            NSData *pixels = raw(CGWindowListCreateImage(page, kCGWindowListOptionIncludingWindow, number,
                                                         kCGWindowImageNominalResolution));
            // It may have gone while it was looked at.
            if (!shown().count) continue;
            double at = now();
            longest = MAX(longest, at - last);
            last = at;
            looks++;
            if (![pixels isEqual:seen.lastObject]) [seen addObject:pixels];
        }
    }
    int levels = 0;
    size_t most = 0;
    for (NSData *one in seen) {
        const uint8_t *a = one.bytes, *b = seen.lastObject.bytes;
        size_t differ = 0;
        for (size_t at = 0; at < one.length; at += 4) {
            int off = 0;
            for (size_t part = at; part < at + 3; part++) off = MAX(off, abs(a[part] - b[part]));
            levels = MAX(levels, off);
            differ += off > 0;
        }
        most = MAX(most, differ);
    }
    return [NSString stringWithFormat:@"%d %.1f %lu %d %zu", looks, longest, (unsigned long)seen.count, levels, most];
}

static NSString *cursor(void) {
    NSCursor *shown = NSCursor.currentSystemCursor;
    NSDictionary<NSString *, NSCursor *> *known = @{
        @"arrow" : NSCursor.arrowCursor,
        @"beam" : NSCursor.IBeamCursor,
        @"hand" : NSCursor.pointingHandCursor,
        @"across" : NSCursor.resizeLeftRightCursor,
        @"down" : NSCursor.resizeUpDownCursor,
    };
    for (NSString *name in known)
        if (NSEqualPoints(known[name].hotSpot, shown.hotSpot) &&
            [known[name].image.TIFFRepresentation isEqual:shown.image.TIFFRepresentation])
            return name;
    return @"other";
}

static double spent(void) {
    struct rusage_info_v2 usage;
    static mach_timebase_info_data_t unit;
    mach_timebase_info(&unit);
    if (proc_pid_rusage(program.processIdentifier, RUSAGE_INFO_V2, (rusage_info_t *)&usage)) return -1;
    return (double)(usage.ri_user_time + usage.ri_system_time) * unit.numer / unit.denom / 1e6;
}

/// Says what comes out of a pipe, line by line, as soon as it does.
static NSThread *hear(NSPipe *pipe, char kind) {
    NSThread *ear = [[NSThread alloc] initWithBlock:^{
        FILE *from = fdopen(pipe.fileHandleForReading.fileDescriptor, "r");
        char *line = NULL;
        size_t room = 0;
        ssize_t length;
        while ((length = getline(&line, &room, from)) > 0) {
            double at = now();
            @autoreleasepool {
                if (line[length - 1] == '\n') line[length - 1] = 0;
                if (kind == 'e' && !strncmp(line, "frame_ns ", 9))
                    say('f', at, @"");
                else
                    say(kind, at, [NSString stringWithUTF8String:line] ?: @"(not text)");
            }
        }
        free(line);
    }];
    ear.qualityOfService = NSQualityOfServiceUserInteractive;
    [ear start];
    return ear;
}

static CGRect area(NSArray<NSString *> *words, NSUInteger from) {
    return CGRectMake(words[from].doubleValue, words[from + 1].doubleValue, words[from + 2].doubleValue,
                      words[from + 3].doubleValue);
}

// What keys are typed with, after it is this one if one is named. The system keeps it for the person, not for a program.
static NSString *typed(NSString *wanted) {
    if (wanted) {
        NSDictionary *named = @{(__bridge id)kTISPropertyInputSourceID: wanted};
        NSArray *found = CFBridgingRelease(TISCreateInputSourceList((__bridge CFDictionaryRef)named, true));
        TISInputSourceRef one = (__bridge TISInputSourceRef)found.firstObject;
        if (!one || TISEnableInputSource(one) || TISSelectInputSource(one)) return @"none";
    }
    // The system tells of a change on the way through this program's loop.
    CFRunLoopRunInMode(kCFRunLoopDefaultMode, .2, false);
    TISInputSourceRef now = TISCopyCurrentKeyboardInputSource();
    NSString *name = (__bridge NSString *)TISGetInputSourceProperty(now, kTISPropertyInputSourceID);
    CFRelease(now);
    return name;
}

// What the person chose for all programs, after it is this if something is named: as the settings do it, which have no
// other way for a program without a desktop of its own.
static NSString *dark(NSString *wanted) {
    void *sky = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY);
    bool (*is)(void) = sky ? dlsym(sky, "SLSGetAppearanceThemeLegacy") : NULL;
    void (*choose)(bool) = sky ? dlsym(sky, "SLSSetAppearanceThemeLegacy") : NULL;
    if (!is || !choose) return @"none";
    if (wanted) choose(wanted.boolValue);
    return is() ? @"1" : @"0";
}

int main(int count, const char **words) {
    now();
    if (count < 2) {
        fprintf(stderr, "usage: eye PROGRAM ARGUMENTS...\n");
        return 2;
    }
    signal(SIGPIPE, SIG_IGN);
    @autoreleasepool {
        if (count == 3 && !strcmp(words[1], "woken")) {
            struct proc_taskinfo of;
            if (proc_pidinfo(atoi(words[2]), PROC_PIDTASKINFO, 0, &of, sizeof of) != sizeof of) return 1;
            printf("%d\n", of.pti_csw);
            return 0;
        }
        if (count >= 4 && !strcmp(words[1], "picture")) {
            NSMutableArray *programs = [NSMutableArray array];
            for (int at = 4; at < count; at++) [programs addObject:@(atoi(words[at]))];
            CGImageRef image = picture(CGRectMake(0, 0, atoi(words[2]), atoi(words[3])), programs);
            if (!image) {
                fprintf(stderr, "the window server gives no picture\n");
                return 1;
            }
            NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithCGImage:image];
            NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            return fwrite(png.bytes, 1, png.length, stdout) == png.length ? 0 : 1;
        }
        kept = [NSMutableDictionary dictionary];
        program = [NSTask new];
        program.executableURL = [NSURL fileURLWithPath:@(words[1])];
        NSMutableArray *arguments = [NSMutableArray array];
        for (int at = 2; at < count; at++) [arguments addObject:@(words[at])];
        program.arguments = arguments;
        NSPipe *input = [NSPipe pipe], *output = [NSPipe pipe], *errors = [NSPipe pipe];
        program.standardInput = input;
        program.standardOutput = output;
        program.standardError = errors;
        program.terminationHandler = ^(NSTask *task) {
            say('x', now(), [NSString stringWithFormat:@"%d", task.terminationStatus]);
        };
        NSError *error = nil;
        if (![program launchAndReturnError:&error]) {
            fprintf(stderr, "%s\n", error.localizedDescription.UTF8String);
            return 1;
        }
        say('a', now(), [NSString stringWithFormat:@"%d", program.processIdentifier]);
        NSArray<NSThread *> *ears = @[ hear(output, 'o'), hear(errors, 'e') ];
        // The system's cursors are there only for a program that is an application. This one stays out of the Dock.
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyProhibited];

        char *line = NULL;
        size_t room = 0;
        ssize_t length;
        while ((length = getline(&line, &room, stdin)) > 0) {
            @autoreleasepool {
                if (line[length - 1] == '\n') line[length - 1] = 0;
                NSString *told = @(line);
                NSArray<NSString *> *said = [told componentsSeparatedByString:@" "];
                NSString *what = said[0], *answer = @"";
                if ([what isEqual:@"tell"]) {
                    NSString *rest = [[told substringFromIndex:5] stringByAppendingString:@"\n"];
                    const char *bytes = rest.UTF8String;
                    double at = now();
                    write(input.fileHandleForWriting.fileDescriptor, bytes, strlen(bytes));
                    say('a', at, @"");
                    continue;
                } else if ([what isEqual:@"windows"]) {
                    answer = windows();
                } else if ([what isEqual:@"bounds"]) {
                    answer = bounds(area(said, 1), (unsigned)strtoul(said[5].UTF8String, NULL, 16));
                } else if ([what isEqual:@"colour"]) {
                    NSData *pixel = look(CGRectMake(said[1].doubleValue, said[2].doubleValue, 1, 1));
                    const uint8_t *of = pixel.bytes;
                    answer = pixel ? [NSString stringWithFormat:@"%02x%02x%02x", of[2], of[1], of[0]] : @"none";
                } else if ([what isEqual:@"keep"]) {
                    kept[said[1]] = look(area(said, 2));
                } else if ([what isEqual:@"apart"]) {
                    answer = [NSString stringWithFormat:@"%.4f", apart(look(area(said, 2)), kept[said[1]])];
                } else if ([what isEqual:@"watch"]) {
                    NSData *old = kept[said[1]], *new = kept[said[2]];
                    CGRect where = area(said, 3);
                    NSThread *watch = [[NSThread alloc] initWithBlock:^{
                        double until = now() + 5000, before = now();
                        int looks = 0;
                        while (now() < until) {
                            @autoreleasepool {
                                double at = now();
                                NSData *seen = look(where);
                                looks++;
                                if (apart(seen, old) > .5) {
                                    say('w', at, [NSString stringWithFormat:@"%.4f %.2f", apart(seen, new),
                                                                            (at - before) / looks]);
                                    return;
                                }
                            }
                        }
                        say('w', now(), @"nothing");
                    }];
                    watch.qualityOfService = NSQualityOfServiceUserInteractive;
                    [watch start];
                } else if ([what isEqual:@"screen"]) {
                    CGRect screen = CGDisplayBounds(CGMainDisplayID());
                    answer = [NSString stringWithFormat:@"%.0f %.0f", screen.size.width, screen.size.height];
                } else if ([what isEqual:@"steady"]) {
                    answer = steady();
                } else if ([what isEqual:@"spent"]) {
                    answer = [NSString stringWithFormat:@"%.2f", spent()];
                } else if ([what isEqual:@"cursor"]) {
                    answer = cursor();
                } else if ([what isEqual:@"typed"]) {
                    answer = typed(said.count > 1 ? said[1] : nil);
                } else if ([what isEqual:@"dark"]) {
                    answer = dark(said.count > 1 ? said[1] : nil);
                } else if ([what isEqual:@"end"]) {
                    break;
                } else {
                    answer = @"what?";
                }
                say('a', now(), answer);
            }
        }
        if (program.running) {
            [program terminate];
            [program waitUntilExit];
        }
        // What it said last is still to be said here.
        for (NSThread *ear in ears)
            while (!ear.finished) usleep(1000);
    }
    return 0;
}
