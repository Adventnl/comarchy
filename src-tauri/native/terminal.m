#import <AppKit/AppKit.h>

bool comarchy_clipboard_has_image(void) {
    return [NSPasteboard.generalPasteboard canReadObjectForClasses:@[[NSImage class]] options:nil];
}
