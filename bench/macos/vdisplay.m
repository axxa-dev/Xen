// For a macOS guest whose GPU has no monitor: a display that exists only in the window server, drawn by
// the GPU, so that windows have somewhere to be composed and Screen Sharing has something to show.
// Uses CoreGraphics' undocumented CGVirtualDisplay, as dummy-display tools do. Test tooling, not part of XEN:
// `docs/development.md`, "Windows and macOS windows", says where it fits.
//   clang -fobjc-arc -framework Foundation -framework CoreGraphics -framework Metal vdisplay.m -o vdisplay
//   ./vdisplay [WIDTH HEIGHT [hidpi]]     runs until killed; the display goes away with it
// It does nothing, and exits with success, where it is not needed: the same guest started with an emulated
// display and no GPU, or a machine with a monitor.
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) dispatch_queue_t queue;
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned int maxPixelsWide;
@property(nonatomic) unsigned int maxPixelsHigh;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned int serialNum;
@property(nonatomic) unsigned int productID;
@property(nonatomic) unsigned int vendorID;
@property(copy, nonatomic) void (^terminationHandler)(id, id);
@end
@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(unsigned int)width height:(unsigned int)height refreshRate:(double)rate;
@end
@interface CGVirtualDisplaySettings : NSObject
@property(retain, nonatomic) NSArray<CGVirtualDisplayMode *> *modes;
@property(nonatomic) unsigned int hiDPI;
@end
@interface CGVirtualDisplay : NSObject
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@property(readonly, nonatomic) CGDirectDisplayID displayID;
@end

int main(int argc, const char **argv) {
  @autoreleasepool {
    unsigned int width = argc > 2 ? (unsigned int)atoi(argv[1]) : 1920;
    unsigned int height = argc > 2 ? (unsigned int)atoi(argv[2]) : 1080;
    BOOL dense = argc > 3;
    // Without a GPU the system draws with, the guest was started with its emulated display, and that is the
    // screen: a second, main display would take the login window away from the console.
    if (MTLCopyAllDevices().count == 0) {
      printf("no Metal device; nothing to do\n");
      return 0;
    }
    // With one, yield to a real display. Two kinds are not real: this tool's own (the instance of the login
    // window is still there when the session's starts) and the placeholder the window server keeps for a
    // session without a screen (vendor 'unkn', model 'virt').
    CGDirectDisplayID present[16];
    uint32_t presentCount = 0;
    CGGetOnlineDisplayList(16, present, &presentCount);
    for (uint32_t i = 0; i < presentCount; i++) {
      uint32_t vendor = CGDisplayVendorNumber(present[i]);
      BOOL placeholder = vendor == 0x756e6b6e && CGDisplayModelNumber(present[i]) == 0x76697274;
      if (vendor != 0x5845 && !placeholder) {
        printf("display %u is there already; nothing to do\n", present[i]);
        return 0;
      }
    }
    CGVirtualDisplayDescriptor *descriptor = [CGVirtualDisplayDescriptor new];
    descriptor.queue = dispatch_get_main_queue();
    descriptor.name = @"XEN test display";
    // The pixel grid is twice the size in points when the display is dense.
    descriptor.maxPixelsWide = dense ? width * 2 : width;
    descriptor.maxPixelsHigh = dense ? height * 2 : height;
    descriptor.sizeInMillimeters = CGSizeMake(width * 25.4 / 96.0, height * 25.4 / 96.0);
    descriptor.vendorID = 0x5845;
    descriptor.productID = 0x4e01;
    descriptor.serialNum = 1;
    CGVirtualDisplay *display = [[CGVirtualDisplay alloc] initWithDescriptor:descriptor];
    if (!display) {
      fprintf(stderr, "the window server refused the display\n");
      return 1;
    }
    CGVirtualDisplaySettings *settings = [CGVirtualDisplaySettings new];
    settings.hiDPI = dense ? 1 : 0;
    settings.modes = @[ [[CGVirtualDisplayMode alloc] initWithWidth:width height:height refreshRate:60] ];
    if (![display applySettings:settings]) {
      fprintf(stderr, "the window server refused the mode\n");
      return 1;
    }
    CGDirectDisplayID made = display.displayID;
    // Put it at the origin, which makes it the main display, and every other display to its right.
    CGDirectDisplayID all[16];
    uint32_t count = 0;
    CGGetOnlineDisplayList(16, all, &count);
    CGDisplayConfigRef change;
    CGBeginDisplayConfiguration(&change);
    CGConfigureDisplayOrigin(change, made, 0, 0);
    int32_t next = (int32_t)width;
    for (uint32_t i = 0; i < count; i++) {
      if (all[i] == made) continue;
      CGConfigureDisplayOrigin(change, all[i], next, 0);
      next += (int32_t)CGDisplayPixelsWide(all[i]);
    }
    CGError error = CGCompleteDisplayConfiguration(change, kCGConfigureForSession);
    printf("display %u %ux%u dense=%d main=%d online=%u arrange=%d\n", made, width, height, dense,
           CGMainDisplayID() == made, count, error);
    fflush(stdout);
    [[NSRunLoop mainRunLoop] run];
  }
  return 0;
}
