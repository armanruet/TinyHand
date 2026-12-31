#import <Cocoa/Cocoa.h>
#import <AVFoundation/AVFoundation.h>
#import <ApplicationServices/ApplicationServices.h>
#import <CoreAudio/CoreAudio.h>
#import <IOKit/hidsystem/IOLLEvent.h>
#import <stdatomic.h>

typedef void (*MenuActionCallback)(int32_t action_id);

static MenuActionCallback g_menu_cb = NULL;

// Action IDs shared with Rust
enum {
    ACT_TOGGLE_DICTATION = 1,
    ACT_LANG_EN          = 2,
    ACT_LANG_BN          = 3,
    ACT_LANG_AUTO        = 4,
    ACT_UNLOAD_MODEL     = 6,
    ACT_OPEN_SETTINGS    = 7,
    ACT_OPEN_MODELS      = 9,
    ACT_QUIT             = 10,
    ACT_MODE_PTT         = 11,
    ACT_MODE_TOGGLE      = 12,
};

// HUD states shared with Rust
enum {
    HUD_HIDDEN     = 0,
    HUD_LOADING    = 1,
    HUD_LISTENING  = 2,
    HUD_FINALIZING = 3,
};

// --- Minimal CoreGraphics Waveform & Status Pill View ---
@interface THHudView : NSView
@property (nonatomic, assign) int32_t hudState;
@property (nonatomic, assign) float audioLevel;
@property (nonatomic, copy) NSString *langBadge;
@property (nonatomic, copy) NSString *previewText;
@end

@implementation THHudView {
    float _bars[9];
    NSDictionary *_badgeAttrs;
    NSDictionary *_statusAttrs;
    NSDictionary *_previewAttrs;
    NSColor *_bgColor;
    NSColor *_borderColor;
    NSColor *_badgeBgColor;
    NSColor *_barColor;
}

- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.wantsLayer = YES;
        _langBadge = @"EN";
        _previewText = @"";
        memset(_bars, 0, sizeof(_bars));
        _bgColor = [NSColor colorWithCalibratedRed:0.09 green:0.10 blue:0.13 alpha:0.90];
        _borderColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.14];
        _badgeBgColor = [NSColor colorWithCalibratedWhite:1.0 alpha:0.11];
        _barColor = [NSColor colorWithCalibratedRed:0.92 green:0.56 blue:0.74 alpha:0.95];
        _badgeAttrs = @{
            NSFontAttributeName: [NSFont monospacedSystemFontOfSize:10.5 weight:NSFontWeightSemibold],
            NSForegroundColorAttributeName: [NSColor colorWithCalibratedWhite:0.92 alpha:0.95],
        };
        _statusAttrs = @{
            NSFontAttributeName: [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium],
            NSForegroundColorAttributeName: [NSColor colorWithCalibratedWhite:0.85 alpha:0.95],
        };
        NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
        ps.lineBreakMode = NSLineBreakByTruncatingHead;
        ps.alignment = NSTextAlignmentLeft;
        _previewAttrs = @{
            NSFontAttributeName: [NSFont systemFontOfSize:12.5 weight:NSFontWeightRegular],
            NSForegroundColorAttributeName: [NSColor colorWithCalibratedWhite:0.96 alpha:0.96],
            NSParagraphStyleAttributeName: ps,
        };
    }
    return self;
}

- (void)pushLevel:(float)lvl {
    for (int i = 0; i < 8; i++) {
        _bars[i] = _bars[i + 1];
    }
    _bars[8] = lvl;
    _audioLevel = lvl;
    [self setNeedsDisplay:YES];
}

- (void)drawRect:(NSRect)dirtyRect {
    [super drawRect:dirtyRect];
    NSRect bounds = self.bounds;
    CGFloat radius = 16.0;

    // Dark translucent pill background
    NSBezierPath *bg = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(bounds, 0.5, 0.5)
                                                       xRadius:radius
                                                       yRadius:radius];
    [_bgColor setFill];
    [bg fill];

    // Subtle border
    [_borderColor setStroke];
    [bg setLineWidth:1.0];
    [bg stroke];

    // Status dot
    NSColor *dotColor = [NSColor systemRedColor];
    if (_hudState == HUD_LOADING) {
        dotColor = [NSColor systemOrangeColor];
    } else if (_hudState == HUD_FINALIZING) {
        dotColor = [NSColor systemBlueColor];
    } else if (_hudState == HUD_LISTENING) {
        dotColor = [NSColor colorWithCalibratedRed:0.98 green:0.30 blue:0.34 alpha:1.0];
    }

    CGFloat topCenterY = (_previewText.length > 0) ? (bounds.size.height - 20.0) : (bounds.size.height * 0.5);
    NSRect dotRect = NSMakeRect(16.0, topCenterY - 4.5, 9.0, 9.0);
    [dotColor setFill];
    [[NSBezierPath bezierPathWithOvalInRect:dotRect] fill];

    // Language badge pill (EN / BN / AUTO)
    NSString *badge = _langBadge ?: @"EN";
    NSSize badgeSize = [badge sizeWithAttributes:_badgeAttrs];
    NSRect badgeBg = NSMakeRect(33.0, topCenterY - 9.0, badgeSize.width + 12.0, 18.0);
    [_badgeBgColor setFill];
    [[NSBezierPath bezierPathWithRoundedRect:badgeBg xRadius:5.0 yRadius:5.0] fill];
    [badge drawAtPoint:NSMakePoint(badgeBg.origin.x + 6.0, topCenterY - badgeSize.height * 0.5)
        withAttributes:_badgeAttrs];

    // Status label or Waveform bars
    CGFloat rightStart = NSMaxX(badgeBg) + 12.0;
    if (_hudState == HUD_LISTENING) {
        CGFloat barW = 3.0;
        CGFloat gap = 3.5;
        CGFloat maxH = 18.0;
        [_barColor setFill];
        for (int i = 0; i < 9; i++) {
            float v = _bars[i];
            CGFloat h = 3.0 + (CGFloat)fminf(1.0f, v) * (maxH - 3.0);
            CGFloat x = rightStart + i * (barW + gap);
            CGFloat y = topCenterY - h * 0.5;
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(x, y, barW, h) xRadius:1.5 yRadius:1.5] fill];
        }
    } else {
        NSString *statusTxt = (_hudState == HUD_LOADING) ? @"Loading model..." : @"Transcribing...";
        NSSize sSize = [statusTxt sizeWithAttributes:_statusAttrs];
        [statusTxt drawAtPoint:NSMakePoint(rightStart, topCenterY - sSize.height * 0.5)
                withAttributes:_statusAttrs];
    }

    // Optional live preview text (supports English + Bengali natively via CoreText)
    if (_previewText.length > 0) {
        NSRect textRect = NSMakeRect(16.0, 9.0, bounds.size.width - 32.0, 20.0);
        [_previewText drawInRect:textRect withAttributes:_previewAttrs];
    }
}
@end

// --- App Controller owning NSStatusItem & Floating NSPanel ---
@interface THAppController : NSObject
@property (nonatomic, strong) NSStatusItem *statusItem;
@property (nonatomic, strong) NSMenuItem *toggleItem;
@property (nonatomic, strong) NSMenuItem *modePttItem;
@property (nonatomic, strong) NSMenuItem *modeToggleItem;
@property (nonatomic, strong) NSMenuItem *langEnItem;
@property (nonatomic, strong) NSMenuItem *langBnItem;
@property (nonatomic, strong) NSMenuItem *langAutoItem;
@property (nonatomic, strong) NSMenuItem *statusSummaryItem;
@property (nonatomic, strong) NSPanel *hudPanel;
@property (nonatomic, strong) THHudView *hudView;
@property (nonatomic, strong) NSImage *iconIdle;
@property (nonatomic, strong) NSImage *iconListening;
@property (nonatomic, strong) NSImage *iconBusy;
@property (nonatomic, assign) int32_t lastIconState;
@end

static THAppController *g_controller = NULL;

// Custom Retina-crisp macOS menu bar template icon (hand cradling soundwave bars)
static NSImage *th_make_menubar_icon(int32_t state) {
    NSImage *img = [NSImage imageWithSize:NSMakeSize(18.0, 18.0) flipped:NO drawingHandler:^BOOL(NSRect dst) {
        (void)dst;
        [[NSColor blackColor] setFill];
        [[NSColor blackColor] setStroke];

        if (state == HUD_LISTENING) {
            // Bold 5-bar active voice waveform
            CGFloat xs[5] = {2.5, 5.5, 8.5, 11.5, 14.5};
            CGFloat hs[5] = {6.0, 11.5, 14.5, 10.5, 5.5};
            for (int i = 0; i < 5; i++) {
                NSRect r = NSMakeRect(xs[i] - 1.0, 9.0 - hs[i] * 0.5, 2.0, hs[i]);
                [[NSBezierPath bezierPathWithRoundedRect:r xRadius:1.0 yRadius:1.0] fill];
            }
            return YES;
        }

        if (state == HUD_LOADING || state == HUD_FINALIZING) {
            // 3-dot processing indicator
            for (int i = 0; i < 3; i++) {
                NSRect r = NSMakeRect(2.5 + i * 5.0, 7.5, 3.0, 3.0);
                [[NSBezierPath bezierPathWithOvalInRect:r] fill];
            }
            return YES;
        }

        // Idle: TinyHand signature emblem — minimalist cradled palm + 3 voice wave bars above
        CGFloat wxs[3] = {6.0, 9.0, 12.0};
        CGFloat whs[3] = {4.5, 7.2, 5.0};
        for (int i = 0; i < 3; i++) {
            NSRect r = NSMakeRect(wxs[i] - 0.9, 12.0 - whs[i] * 0.5, 1.8, whs[i]);
            [[NSBezierPath bezierPathWithRoundedRect:r xRadius:0.9 yRadius:0.9] fill];
        }

        // Stylized open hand silhouette underneath the soundwave
        NSBezierPath *hand = [NSBezierPath bezierPath];
        [hand moveToPoint:NSMakePoint(2.2, 5.6)];
        [hand curveToPoint:NSMakePoint(7.2, 6.9)
             controlPoint1:NSMakePoint(3.4, 7.1)
             controlPoint2:NSMakePoint(5.4, 7.3)];
        [hand lineToPoint:NSMakePoint(10.6, 6.3)];
        [hand curveToPoint:NSMakePoint(15.6, 8.0)
             controlPoint1:NSMakePoint(12.6, 6.7)
             controlPoint2:NSMakePoint(14.6, 8.4)];
        [hand curveToPoint:NSMakePoint(10.2, 3.0)
             controlPoint1:NSMakePoint(16.0, 6.8)
             controlPoint2:NSMakePoint(13.0, 3.2)];
        [hand curveToPoint:NSMakePoint(3.4, 3.2)
             controlPoint1:NSMakePoint(7.6, 2.8)
             controlPoint2:NSMakePoint(5.2, 2.8)];
        [hand closePath];
        [hand fill];
        return YES;
    }];
    [img setTemplate:YES];
    return img;
}

@implementation THAppController

- (void)setupStatusItem {
    self.iconIdle = th_make_menubar_icon(HUD_HIDDEN);
    self.iconListening = th_make_menubar_icon(HUD_LISTENING);
    self.iconBusy = th_make_menubar_icon(HUD_LOADING);
    self.lastIconState = -1;

    self.statusItem = [[NSStatusBar systemStatusBar] statusItemWithLength:NSVariableStatusItemLength];
    NSStatusBarButton *btn = self.statusItem.button;
    if (btn) {
        btn.image = self.iconIdle;
        btn.toolTip = @"TinyHand — Offline Dictation";
    }

    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"TinyHand"];
    [menu setAutoenablesItems:NO];

    self.statusSummaryItem = [[NSMenuItem alloc] initWithTitle:@"Idle • Model unloaded" action:nil keyEquivalent:@""];
    self.statusSummaryItem.enabled = NO;
    [menu addItem:self.statusSummaryItem];
    [menu addItem:[NSMenuItem separatorItem]];

    self.toggleItem = [self makeItem:@"Start Dictation" tag:ACT_TOGGLE_DICTATION];
    [menu addItem:self.toggleItem];
    [menu addItem:[NSMenuItem separatorItem]];

    /* Toggle mode commented out for now (Push-to-Talk only):
    // Mode quick switcher
    self.modePttItem = [self makeItem:@"Mode: Push-to-Talk" tag:ACT_MODE_PTT];
    self.modeToggleItem = [self makeItem:@"Mode: Toggle" tag:ACT_MODE_TOGGLE];
    [menu addItem:self.modePttItem];
    [menu addItem:self.modeToggleItem];
    [menu addItem:[NSMenuItem separatorItem]];
    */

    // Language quick switcher
    self.langEnItem = [self makeItem:@"Language: English" tag:ACT_LANG_EN];
    self.langBnItem = [self makeItem:@"Language: Bengali" tag:ACT_LANG_BN];
    self.langAutoItem = [self makeItem:@"Language: Auto (EN / BN)" tag:ACT_LANG_AUTO];
    [menu addItem:self.langEnItem];
    [menu addItem:self.langBnItem];
    [menu addItem:self.langAutoItem];
    [menu addItem:[NSMenuItem separatorItem]];

    [menu addItem:[self makeItem:@"Unload Model Now (Free RAM)" tag:ACT_UNLOAD_MODEL]];
    [menu addItem:[NSMenuItem separatorItem]];

    [menu addItem:[self makeItem:@"Settings..." tag:ACT_OPEN_SETTINGS]];
    [menu addItem:[self makeItem:@"Models..." tag:ACT_OPEN_MODELS]];
    [menu addItem:[NSMenuItem separatorItem]];

    [menu addItem:[self makeItem:@"Quit TinyHand" tag:ACT_QUIT]];
    self.statusItem.menu = menu;
}

- (NSMenuItem *)makeItem:(NSString *)title tag:(int32_t)tag {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:@selector(onMenuItem:) keyEquivalent:@""];
    item.target = self;
    item.tag = tag;
    return item;
}

- (void)onMenuItem:(NSMenuItem *)sender {
    if (g_menu_cb) {
        g_menu_cb((int32_t)sender.tag);
    }
}

- (void)ensureHudCreated:(BOOL)withPreview {
    CGFloat w = withPreview ? 340.0 : 186.0;
    CGFloat h = withPreview ? 64.0 : 38.0;

    NSScreen *screen = [NSScreen mainScreen] ?: [[NSScreen screens] firstObject];
    NSRect visible = screen ? screen.visibleFrame : NSMakeRect(0, 0, 1280, 800);
    CGFloat x = visible.origin.x + (visible.size.width - w) * 0.5;
    CGFloat y = visible.origin.y + 44.0;
    NSRect frame = NSMakeRect(x, y, w, h);

    if (!self.hudPanel) {
        NSPanel *panel = [[NSPanel alloc] initWithContentRect:frame
                                                    styleMask:(NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel)
                                                      backing:NSBackingStoreBuffered
                                                        defer:YES];
        panel.opaque = NO;
        panel.backgroundColor = [NSColor clearColor];
        panel.hasShadow = YES;
        panel.level = NSFloatingWindowLevel;
        panel.ignoresMouseEvents = YES;
        panel.hidesOnDeactivate = NO;
        panel.collectionBehavior = (NSWindowCollectionBehaviorCanJoinAllSpaces |
                                    NSWindowCollectionBehaviorFullScreenAuxiliary |
                                    NSWindowCollectionBehaviorTransient);

        THHudView *view = [[THHudView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
        panel.contentView = view;
        self.hudPanel = panel;
        self.hudView = view;
    } else {
        if (!NSEqualSizes(self.hudPanel.frame.size, frame.size)) {
            [self.hudPanel setFrame:frame display:NO];
            [self.hudView setFrame:NSMakeRect(0, 0, w, h)];
        }
    }
}

- (void)destroyHud {
    if (self.hudPanel) {
        [self.hudPanel orderOut:nil];
        [self.hudPanel close];
        self.hudPanel = nil;
        self.hudView = nil;
    }
}

@end

// --- C Exports called from Rust ---

void th_app_init(MenuActionCallback cb) {
    @autoreleasepool {
        g_menu_cb = cb;
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        g_controller = [[THAppController alloc] init];
        [g_controller setupStatusItem];
    }
}

void th_app_run(void) {
    @autoreleasepool {
        [[NSApplication sharedApplication] run];
    }
}

void th_app_quit(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [g_controller destroyHud];
        [[NSApplication sharedApplication] terminate:nil];
    });
}

void th_tray_update(int32_t state, int32_t lang_mode, int32_t hotkey_mode, const char *summary_utf8) {
    @autoreleasepool {
        NSString *summary = summary_utf8 ? [NSString stringWithUTF8String:summary_utf8] : @"";
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!g_controller) return;
            g_controller.statusSummaryItem.title = summary;
            g_controller.toggleItem.title = (state == HUD_LISTENING) ? @"Stop Dictation" : @"Start Dictation";

            g_controller.modePttItem.state    = (hotkey_mode == 0) ? NSControlStateValueOn : NSControlStateValueOff;
            g_controller.modeToggleItem.state = (hotkey_mode == 1) ? NSControlStateValueOn : NSControlStateValueOff;

            g_controller.langEnItem.state   = (lang_mode == 0) ? NSControlStateValueOn : NSControlStateValueOff;
            g_controller.langBnItem.state   = (lang_mode == 1) ? NSControlStateValueOn : NSControlStateValueOff;
            g_controller.langAutoItem.state = (lang_mode == 2) ? NSControlStateValueOn : NSControlStateValueOff;

            int32_t iconKey = (state == HUD_LISTENING) ? HUD_LISTENING
                            : (state == HUD_LOADING || state == HUD_FINALIZING) ? HUD_LOADING
                            : HUD_HIDDEN;
            if (g_controller.lastIconState != iconKey) {
                g_controller.lastIconState = iconKey;
                NSStatusBarButton *btn = g_controller.statusItem.button;
                if (btn) {
                    btn.image = (iconKey == HUD_LISTENING) ? g_controller.iconListening
                              : (iconKey == HUD_LOADING) ? g_controller.iconBusy
                              : g_controller.iconIdle;
                }
            }
        });
    }
}

void th_hud_update(int32_t state, float audio_level, const char *lang_badge_utf8, const char *preview_utf8) {
    @autoreleasepool {
        NSString *badge = lang_badge_utf8 ? [NSString stringWithUTF8String:lang_badge_utf8] : @"EN";
        NSString *preview = preview_utf8 ? [NSString stringWithUTF8String:preview_utf8] : @"";
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!g_controller) return;
            if (state == HUD_HIDDEN) {
                [g_controller destroyHud];
                return;
            }
            BOOL hasPreview = (preview.length > 0);
            [g_controller ensureHudCreated:hasPreview];
            g_controller.hudView.hudState = state;
            g_controller.hudView.langBadge = badge;
            g_controller.hudView.previewText = preview;
            [g_controller.hudView pushLevel:audio_level];
            if (!g_controller.hudPanel.isVisible) {
                [g_controller.hudPanel orderFrontRegardless];
            }
        });
    }
}

// --- Native NSPasteboard Snapshot / Write / Restore (Main-Thread Safe + Transient Privacy Markers) ---

static NSArray<NSDictionary<NSPasteboardType, NSData *> *> *g_saved_pb_items = nil;
static NSInteger g_expected_pb_change_count = -1;
static BOOL g_saved_pb_overflowed = NO;

static void th_run_on_main_sync(dispatch_block_t block) {
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_sync(dispatch_get_main_queue(), block);
    }
}

// Snapshot clipboard items (skipping payloads > 10 MiB to keep RAM bounded)
void th_pasteboard_snapshot(void) {
    th_run_on_main_sync(^{
        @autoreleasepool {
            NSPasteboard *pb = [NSPasteboard generalPasteboard];
            NSMutableArray *saved = [NSMutableArray array];
            const NSUInteger maxBytes = 10 * 1024 * 1024;
            NSUInteger total = 0;
            BOOL overflow = NO;

            for (NSPasteboardItem *item in pb.pasteboardItems) {
                NSMutableDictionary<NSPasteboardType, NSData *> *dict = [NSMutableDictionary dictionary];
                for (NSPasteboardType t in item.types) {
                    NSData *data = [item dataForType:t];
                    if (data) {
                        if ((total + data.length) <= maxBytes) {
                            dict[t] = data;
                            total += data.length;
                        } else {
                            overflow = YES;
                        }
                    }
                }
                if (dict.count > 0) {
                    [saved addObject:dict];
                }
            }
            g_saved_pb_items = overflow ? nil : saved;
            g_saved_pb_overflowed = overflow;
        }
    });
}

void th_pasteboard_set_string(const char *utf8) {
    if (!utf8) return;
    @autoreleasepool {
        NSString *str = [NSString stringWithUTF8String:utf8];
        if (!str) return;
        th_run_on_main_sync(^{
            @autoreleasepool {
                NSPasteboard *pb = [NSPasteboard generalPasteboard];
                [pb clearContents];
                NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
                [item setString:str forType:NSPasteboardTypeString];
                // Privacy markers so clipboard managers & Universal Clipboard ignore transient dictation pastes
                NSData *empty = [NSData data];
                [item setData:empty forType:@"org.nspasteboard.TransientType"];
                [item setData:empty forType:@"org.nspasteboard.AutoGeneratedType"];
                [pb writeObjects:@[item]];
                g_expected_pb_change_count = pb.changeCount;
            }
        });
    }
}

void th_pasteboard_restore_if_unchanged(void) {
    th_run_on_main_sync(^{
        @autoreleasepool {
            if (g_saved_pb_overflowed || !g_saved_pb_items) {
                g_saved_pb_items = nil;
                g_saved_pb_overflowed = NO;
                g_expected_pb_change_count = -1;
                return;
            }
            NSPasteboard *pb = [NSPasteboard generalPasteboard];
            if (g_expected_pb_change_count >= 0 && pb.changeCount == g_expected_pb_change_count) {
                [pb clearContents];
                NSMutableArray<NSPasteboardItem *> *items = [NSMutableArray array];
                for (NSDictionary<NSPasteboardType, NSData *> *dict in g_saved_pb_items) {
                    NSPasteboardItem *item = [[NSPasteboardItem alloc] init];
                    for (NSPasteboardType t in dict) {
                        [item setData:dict[t] forType:t];
                    }
                    [items addObject:item];
                }
                if (items.count > 0) {
                    [pb writeObjects:items];
                }
            }
            g_saved_pb_items = nil;
            g_saved_pb_overflowed = NO;
            g_expected_pb_change_count = -1;
        }
    });
}

// --- Permissions ---

bool th_accessibility_trusted(bool prompt) {
    @autoreleasepool {
        if (prompt) {
            NSDictionary *opts = @{(__bridge id)kAXTrustedCheckOptionPrompt: @YES};
            return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts);
        }
        return AXIsProcessTrusted();
    }
}

int32_t th_microphone_status(void) {
    @autoreleasepool {
        AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        switch (st) {
            case AVAuthorizationStatusAuthorized: return 1;
            case AVAuthorizationStatusDenied:
            case AVAuthorizationStatusRestricted: return -1;
            default: return 0; // NotDetermined
        }
    }
}

void th_request_microphone_access(void) {
    @autoreleasepool {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) {
            (void)granted;
        }];
    }
}

void th_open_url(const char *url_utf8) {
    if (!url_utf8) return;
    @autoreleasepool {
        NSString *s = [NSString stringWithUTF8String:url_utf8];
        if (!s) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            NSURL *u = [NSURL URLWithString:s];
            if (u) {
                [[NSWorkspace sharedWorkspace] openURL:u];
            }
        });
    }
}

void th_activate_pid(int32_t pid) {
    dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
            NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
            if (app) {
                [app activateWithOptions:0];
            }
        }
    });
}

// --- Native macOS CoreAudio System Mute While Recording ---

static AudioDeviceID g_muted_device = kAudioObjectUnknown;
static UInt32 g_prev_mute_state = 0;
static BOOL g_did_mute_system = NO;

static AudioDeviceID get_default_output_device(void) {
    AudioDeviceID dev = kAudioObjectUnknown;
    UInt32 size = sizeof(dev);
    AudioObjectPropertyAddress addr = {
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyElementMain
    };
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &addr, 0, NULL, &size, &dev) == noErr) {
        return dev;
    }
    return kAudioObjectUnknown;
}

void th_system_audio_mute_begin(void) {
    if (g_did_mute_system) return;
    AudioDeviceID dev = get_default_output_device();
    if (dev == kAudioObjectUnknown) return;

    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyMute,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain
    };
    if (!AudioObjectHasProperty(dev, &addr)) return;

    UInt32 muted = 0;
    UInt32 size = sizeof(muted);
    if (AudioObjectGetPropertyData(dev, &addr, 0, NULL, &size, &muted) != noErr) return;

    g_muted_device = dev;
    g_prev_mute_state = muted;
    if (muted == 0) {
        UInt32 one = 1;
        if (AudioObjectSetPropertyData(dev, &addr, 0, NULL, sizeof(one), &one) == noErr) {
            g_did_mute_system = YES;
        }
    }
}

void th_system_audio_mute_end(void) {
    if (!g_did_mute_system || g_muted_device == kAudioObjectUnknown) {
        g_did_mute_system = NO;
        g_muted_device = kAudioObjectUnknown;
        return;
    }
    AudioObjectPropertyAddress addr = {
        kAudioDevicePropertyMute,
        kAudioDevicePropertyScopeOutput,
        kAudioObjectPropertyElementMain
    };
    UInt32 val = g_prev_mute_state;
    AudioObjectSetPropertyData(g_muted_device, &addr, 0, NULL, sizeof(val), &val);
    g_did_mute_system = NO;
    g_muted_device = kAudioObjectUnknown;
}

// --- Native macOS NSEvent Local Shortcut Recorder (supports Right/Left modifiers + punctuation like Right Option + .) ---

static id g_shortcut_monitor = nil;
static NSString *g_captured_shortcut = nil;
static NSString *g_live_modifiers = nil;
static NSString *g_pending_mod_only = nil;
static BOOL g_capture_active = NO;

static NSString *th_keycode_name(unsigned short kc) {
    switch (kc) {
        case 0: return @"a"; case 1: return @"s"; case 2: return @"d"; case 3: return @"f";
        case 4: return @"h"; case 5: return @"g"; case 6: return @"z"; case 7: return @"x";
        case 8: return @"c"; case 9: return @"v"; case 11: return @"b"; case 12: return @"q";
        case 13: return @"w"; case 14: return @"e"; case 15: return @"r"; case 16: return @"y";
        case 17: return @"t"; case 18: return @"1"; case 19: return @"2"; case 20: return @"3";
        case 21: return @"4"; case 22: return @"6"; case 23: return @"5"; case 24: return @"=";
        case 25: return @"9"; case 26: return @"7"; case 27: return @"-"; case 28: return @"8";
        case 29: return @"0"; case 30: return @"]"; case 31: return @"o"; case 32: return @"u";
        case 33: return @"["; case 34: return @"i"; case 35: return @"p"; case 36: return @"return";
        case 37: return @"l"; case 38: return @"j"; case 39: return @"'"; case 40: return @"k";
        case 41: return @";"; case 42: return @"\\"; case 43: return @","; case 44: return @"/";
        case 45: return @"n"; case 46: return @"m"; case 47: return @"."; case 48: return @"tab";
        case 49: return @"space"; case 50: return @"`"; case 51: return @"backspace"; case 53: return @"escape";
        case 117: return @"delete"; case 123: return @"left"; case 124: return @"right";
        case 125: return @"down"; case 126: return @"up";
        case 122: return @"f1"; case 120: return @"f2"; case 99: return @"f3"; case 118: return @"f4";
        case 96: return @"f5"; case 97: return @"f6"; case 98: return @"f7"; case 100: return @"f8";
        case 101: return @"f9"; case 109: return @"f10"; case 103: return @"f11"; case 111: return @"f12";
        default: return nil;
    }
}

static NSArray<NSString *> *th_side_modifiers_from_flags(NSEventModifierFlags flags) {
    NSMutableArray<NSString *> *parts = [NSMutableArray array];
    NSUInteger raw = (NSUInteger)flags;
    if (raw & NX_DEVICELCMDKEYMASK) [parts addObject:@"left_command"];
    if (raw & NX_DEVICERCMDKEYMASK) [parts addObject:@"right_command"];
    if (!(raw & (NX_DEVICELCMDKEYMASK | NX_DEVICERCMDKEYMASK)) && (flags & NSEventModifierFlagCommand)) {
        [parts addObject:@"cmd"];
    }

    if (raw & NX_DEVICELCTLKEYMASK) [parts addObject:@"left_control"];
    if (raw & NX_DEVICERCTLKEYMASK) [parts addObject:@"right_control"];
    if (!(raw & (NX_DEVICELCTLKEYMASK | NX_DEVICERCTLKEYMASK)) && (flags & NSEventModifierFlagControl)) {
        [parts addObject:@"ctrl"];
    }

    if (raw & NX_DEVICELALTKEYMASK) [parts addObject:@"left_option"];
    if (raw & NX_DEVICERALTKEYMASK) [parts addObject:@"right_option"];
    if (!(raw & (NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK)) && (flags & NSEventModifierFlagOption)) {
        [parts addObject:@"option"];
    }

    if (raw & NX_DEVICELSHIFTKEYMASK) [parts addObject:@"left_shift"];
    if (raw & NX_DEVICERSHIFTKEYMASK) [parts addObject:@"right_shift"];
    if (!(raw & (NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK)) && (flags & NSEventModifierFlagShift)) {
        [parts addObject:@"shift"];
    }

    if (flags & NSEventModifierFlagFunction) {
        [parts addObject:@"fn"];
    }
    return parts;
}

static NSString *th_modifier_keycode_name(unsigned short kc) {
    switch (kc) {
        case 61: return @"right_option";
        case 58: return @"left_option";
        case 54: return @"right_command";
        case 55: return @"left_command";
        case 60: return @"right_shift";
        case 56: return @"left_shift";
        case 62: return @"right_control";
        case 59: return @"left_control";
        case 63: return @"fn";
        default: return nil;
    }
}

void th_shortcut_capture_stop(void) {
    if (g_shortcut_monitor) {
        [NSEvent removeMonitor:g_shortcut_monitor];
        g_shortcut_monitor = nil;
    }
    g_capture_active = NO;
    g_live_modifiers = nil;
    g_pending_mod_only = nil;
}

void th_shortcut_capture_start(void) {
    th_shortcut_capture_stop();
    g_captured_shortcut = nil;
    g_live_modifiers = nil;
    g_pending_mod_only = nil;
    g_capture_active = YES;

    NSEventMask mask = NSEventMaskKeyDown | NSEventMaskFlagsChanged;
    g_shortcut_monitor = [NSEvent addLocalMonitorForEventsMatchingMask:mask handler:^NSEvent *(NSEvent *event) {
        if (!g_capture_active) return event;

        if (event.type == NSEventTypeKeyDown) {
            NSString *kname = th_keycode_name(event.keyCode);
            if (!kname) return nil;

            NSMutableArray<NSString *> *parts = [NSMutableArray arrayWithArray:th_side_modifiers_from_flags(event.modifierFlags)];
            // Avoid spurious "fn" flag macOS attaches to F-keys and arrow keys
            if ([kname hasPrefix:@"f"] || [kname isEqualToString:@"left"] || [kname isEqualToString:@"right"] ||
                [kname isEqualToString:@"up"] || [kname isEqualToString:@"down"] || [kname isEqualToString:@"delete"]) {
                [parts removeObject:@"fn"];
            }
            [parts addObject:kname];
            g_captured_shortcut = [parts componentsJoinedByString:@"+"];
            th_shortcut_capture_stop();
            return nil; // swallow keystroke
        }

        if (event.type == NSEventTypeFlagsChanged) {
            NSArray<NSString *> *mods = th_side_modifiers_from_flags(event.modifierFlags);
            if (mods.count > 0) {
                g_live_modifiers = [mods componentsJoinedByString:@"+"];
                NSString *modKc = th_modifier_keycode_name(event.keyCode);
                if (mods.count == 1 && modKc) {
                    g_pending_mod_only = modKc;
                } else {
                    g_pending_mod_only = nil;
                }
            } else {
                // All modifiers released without pressing a normal key -> commit modifier-only trigger!
                if (g_pending_mod_only) {
                    g_captured_shortcut = g_pending_mod_only;
                    th_shortcut_capture_stop();
                } else {
                    g_live_modifiers = nil;
                }
            }
            return nil;
        }

        return event;
    }];
}

// Returns: 0 = idle/nothing yet, 1 = live modifiers held (written to buf), 2 = final shortcut captured (written to buf)
int32_t th_shortcut_capture_poll(char *buf, int32_t buf_len) {
    if (!buf || buf_len <= 1) return 0;
    if (g_captured_shortcut) {
        const char *utf8 = [g_captured_shortcut UTF8String];
        if (utf8) {
            strlcpy(buf, utf8, (size_t)buf_len);
        }
        g_captured_shortcut = nil;
        return 2;
    }
    if (g_capture_active && g_live_modifiers) {
        const char *utf8 = [g_live_modifiers UTF8String];
        if (utf8) {
            strlcpy(buf, utf8, (size_t)buf_len);
        }
        return 1;
    }
    return 0;
}

// --- Native macOS Main-RunLoop Global Hotkey Tap + NSEvent Global Monitor Backup ---

typedef bool (*THKeyEventCallback)(int32_t ev_type, uint16_t keycode, uint64_t flags, bool is_autorepeat, int32_t source_id);

static THKeyEventCallback g_key_cb = NULL;
static CFMachPortRef g_event_tap = NULL;
static CFRunLoopSourceRef g_event_tap_src = NULL;
static id g_global_nsevent_monitor = nil;
static _Atomic(bool) g_tap_active = false;
static _Atomic(bool) g_monitor_active = false;
static int32_t g_tap_location = -1; // 0 = HID, 1 = Session

static void th_teardown_event_tap(void) {
    atomic_store(&g_tap_active, false);
    if (g_event_tap_src) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), g_event_tap_src, kCFRunLoopCommonModes);
        CFRelease(g_event_tap_src);
        g_event_tap_src = NULL;
    }
    if (g_event_tap) {
        CFMachPortInvalidate(g_event_tap);
        CFRelease(g_event_tap);
        g_event_tap = NULL;
    }
    g_tap_location = -1;
}

static CGEventRef th_cg_tap_callback(CGEventTapProxy proxy, CGEventType type, CGEventRef event, void *userInfo) {
    (void)proxy;
    (void)userInfo;
    if (type == kCGEventTapDisabledByTimeout || type == kCGEventTapDisabledByUserInput) {
        if (g_event_tap && CFMachPortIsValid(g_event_tap)) {
            CGEventTapEnable(g_event_tap, true);
        }
        return event;
    }
    if (!g_key_cb) return event;

    int32_t ev_type = 0;
    if (type == kCGEventKeyDown) ev_type = 10;
    else if (type == kCGEventKeyUp) ev_type = 11;
    else if (type == kCGEventFlagsChanged) ev_type = 12;
    else return event;

    uint16_t kc = (uint16_t)CGEventGetIntegerValueField(event, kCGKeyboardEventKeycode);
    uint64_t flags = (uint64_t)CGEventGetFlags(event);
    bool autorepeat = (CGEventGetIntegerValueField(event, kCGKeyboardEventAutorepeat) != 0);

    bool swallow = g_key_cb(ev_type, kc, flags, autorepeat, g_tap_location);
    if (swallow) {
        return NULL;
    }
    return event;
}

static void th_try_install_event_tap(void) {
    if (g_event_tap != NULL) {
        if (CFMachPortIsValid(g_event_tap)) {
            if (!CGEventTapIsEnabled(g_event_tap)) {
                CGEventTapEnable(g_event_tap, true);
            }
            return;
        }
        th_teardown_event_tap();
    }
    if (!AXIsProcessTrusted()) return;

    CGEventMask mask = CGEventMaskBit(kCGEventKeyDown) |
                       CGEventMaskBit(kCGEventKeyUp) |
                       CGEventMaskBit(kCGEventFlagsChanged);

    CFMachPortRef tap = CGEventTapCreate(
        kCGHIDEventTap,
        kCGHeadInsertEventTap,
        kCGEventTapOptionDefault,
        mask,
        th_cg_tap_callback,
        NULL
    );
    int32_t loc = 0;
    if (!tap) {
        tap = CGEventTapCreate(
            kCGSessionEventTap,
            kCGHeadInsertEventTap,
            kCGEventTapOptionDefault,
            mask,
            th_cg_tap_callback,
            NULL
        );
        loc = 1;
    }
    if (!tap) {
        return;
    }

    CFRunLoopSourceRef src = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0);
    CFRunLoopAddSource(CFRunLoopGetMain(), src, kCFRunLoopCommonModes);
    CGEventTapEnable(tap, true);

    g_event_tap = tap;
    g_event_tap_src = src;
    g_tap_location = loc;
    atomic_store(&g_tap_active, true);
}

static void th_install_global_nsevent_backup(void) {
    if (g_global_nsevent_monitor != nil) return;
    NSEventMask mask = NSEventMaskKeyDown | NSEventMaskKeyUp | NSEventMaskFlagsChanged;
    g_global_nsevent_monitor = [NSEvent addGlobalMonitorForEventsMatchingMask:mask handler:^(NSEvent *event) {
        if (!g_key_cb) return;
        // Skip backup whenever the active CGEventTap is healthy & enabled
        if (atomic_load(&g_tap_active) && g_event_tap && CFMachPortIsValid(g_event_tap) && CGEventTapIsEnabled(g_event_tap)) {
            return;
        }
        int32_t ev_type = 0;
        if (event.type == NSEventTypeKeyDown) ev_type = 10;
        else if (event.type == NSEventTypeKeyUp) ev_type = 11;
        else if (event.type == NSEventTypeFlagsChanged) ev_type = 12;
        else return;

        uint16_t kc = (uint16_t)event.keyCode;
        uint64_t flags = (uint64_t)event.modifierFlags;
        bool autorepeat = (event.type == NSEventTypeKeyDown) ? event.isARepeat : false;
        g_key_cb(ev_type, kc, flags, autorepeat, 2);
    }];
    if (g_global_nsevent_monitor != nil) {
        atomic_store(&g_monitor_active, true);
    }
}

void th_hotkey_start(THKeyEventCallback cb) {
    g_key_cb = cb;
    dispatch_async(dispatch_get_main_queue(), ^{
        th_try_install_event_tap();
        th_install_global_nsevent_backup();

        // Low-overhead timer: 2s while waiting for Accessibility, 15s health check once attached
        NSTimer *timer = [NSTimer scheduledTimerWithTimeInterval:2.0 repeats:YES block:^(NSTimer *t) {
            th_try_install_event_tap();
            if (atomic_load(&g_tap_active)) {
                t.tolerance = 2.0;
            }
        }];
        timer.tolerance = 0.5;
    });
}

bool th_hotkey_is_active(void) {
    return atomic_load(&g_tap_active) || atomic_load(&g_monitor_active);
}
