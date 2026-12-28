// Another program, for bench/macos/carry.py: it takes files and texts from what is dragged over it, and says what it was given.
//
//   taker late|early|refuses X Y
//
// `late` reads what is let go over it. `early` reads as soon as something comes over it, and again as it is let go.
// `refuses` reads early and takes nothing. X and Y are its corner, from the top left of the screen. A report on standard
// output is `ready`, `over`, `early TYPE CONTENT` or `dropped TYPE CONTENT`. It ends with its standard input.
#import <AppKit/AppKit.h>

static NSString *way;

static void reads(NSPasteboard *board, const char *when) {
    for (NSPasteboardItem *item in board.pasteboardItems) {
        for (NSPasteboardType type in @[ NSPasteboardTypeFileURL, NSPasteboardTypeString ]) {
            NSString *content = [item.types containsObject:type] ? [item stringForType:type] : nil;
            if (content) {
                printf("%s %s %s\n", when, type.UTF8String, content.UTF8String);
            }
        }
    }
}

@interface Taker : NSView
@end

@implementation Taker
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)info {
    if (![way isEqual:@"late"]) {
        reads(info.draggingPasteboard, "early");
    }
    printf("over\n");
    fflush(stdout);
    return [self draggingUpdated:info];
}
- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)info {
    return [way isEqual:@"refuses"] ? NSDragOperationNone : NSDragOperationCopy;
}
- (BOOL)performDragOperation:(id<NSDraggingInfo>)info {
    reads(info.draggingPasteboard, "dropped");
    fflush(stdout);
    return YES;
}
@end

int main(int count, const char **words) {
    @autoreleasepool {
        if (count < 4) {
            return 2;
        }
        way = @(words[1]);
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        [NSApp finishLaunching];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 200, 200)
                                                       styleMask:NSWindowStyleMaskTitled
                                                         backing:NSBackingStoreBuffered
                                                           defer:NO];
        Taker *view = [Taker new];
        window.contentView = view;
        [view registerForDraggedTypes:@[ NSPasteboardTypeFileURL, NSPasteboardTypeString ]];
        double height = NSScreen.screens[0].frame.size.height;
        [window setFrameTopLeftPoint:NSMakePoint(atof(words[2]), height - atof(words[3]))];
        [window orderFrontRegardless];
        printf("ready\n");
        fflush(stdout);
        [NSThread detachNewThreadWithBlock:^{
            while (getchar() != EOF) {
            }
            exit(0);
        }];
        [NSApp run];
    }
    return 0;
}
