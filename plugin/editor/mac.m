#import <WebKit/WebKit.h>

// Instances in different plugin bundles can share the class. Store the
// callbacks with the instance, so each request returns to the right image.
typedef char *(*Request)(const void *, const char *, size_t);
typedef void (*Release)(char *);
@interface AutoSynthWebBridgeV1 : NSObject <WKScriptMessageHandlerWithReply, WKNavigationDelegate, WKUIDelegate>
@property(nonatomic) const void *context;
@property(nonatomic) Request request;
@property(nonatomic) Release dispose;
@property(nonatomic, weak) NSOpenPanel *panel;
@end

@implementation AutoSynthWebBridgeV1
- (void)userContentController:(WKUserContentController *)controller
      didReceiveScriptMessage:(WKScriptMessage *)message
                 replyHandler:(void (^)(id, NSString *))reply {
    if (!self.context || !message.frameInfo.mainFrame ||
        ![message.body isKindOfClass:NSString.class] || !NSThread.isMainThread ||
        [message.body length] > 1048704) {
        reply(nil, @"Unavailable editor");
        return;
    }
    NSData *data = [message.body dataUsingEncoding:NSUTF8StringEncoding];
    if (!data.length || data.length > 1048704) {
        reply(nil, @"Invalid message size");
        return;
    }
    char *result = self.request(self.context, data.bytes, data.length);
    if (!result) {
        reply(nil, @"Editor request failed");
        return;
    }
    NSString *answer = [NSString stringWithUTF8String:result];
    self.dispose(result);
    if ([answer hasPrefix:@"!"]) reply(nil, [answer substringFromIndex:1]);
    else reply(answer, nil);
}

- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action
decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    BOOL local = action.targetFrame.mainFrame &&
        [action.request.URL.absoluteString isEqualToString:@"about:blank"];
    decide(local ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView runOpenPanelWithParameters:(WKOpenPanelParameters *)parameters
initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(NSArray<NSURL *> *))finish {
    if (!frame.mainFrame || !webView.window || self.panel) {
        finish(nil);
        return;
    }
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    self.panel = panel;
    panel.allowsMultipleSelection = NO;
    panel.canChooseDirectories = NO;
    [panel beginSheetModalForWindow:webView.window completionHandler:^(NSModalResponse result) {
        self.panel = nil;
        finish(result == NSModalResponseOK && self.context ? panel.URLs : nil);
    }];
}
@end

void *as_open(NSView *parent, const char *html, const void *context, Request request, Release dispose) {
    if (!NSThread.isMainThread) return NULL;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    AutoSynthWebBridgeV1 *bridge = [AutoSynthWebBridgeV1 new];
    bridge.context = context;
    bridge.request = request;
    bridge.dispose = dispose;
    [config.userContentController addScriptMessageHandlerWithReply:bridge
        contentWorld:WKContentWorld.pageWorld name:@"synth"];
    WKWebView *web = [[WKWebView alloc] initWithFrame:parent.bounds configuration:config];
    web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    web.navigationDelegate = bridge;
    web.UIDelegate = bridge;
    [parent addSubview:web];
    [web loadHTMLString:[NSString stringWithUTF8String:html] baseURL:nil];
    return (__bridge_retained void *)web;
}

void as_size(WKWebView *web, double w, double h) { web.frame = NSMakeRect(0, 0, w, h); }
void as_hide(WKWebView *web, bool hidden) { web.hidden = hidden; }

void as_close(void *handle) {
    WKWebView *web = (__bridge_transfer WKWebView *)handle;
    AutoSynthWebBridgeV1 *bridge = (AutoSynthWebBridgeV1 *)web.navigationDelegate;
    bridge.context = NULL;
    [bridge.panel cancel:nil];
    web.navigationDelegate = nil;
    web.UIDelegate = nil;
    [web.configuration.userContentController removeScriptMessageHandlerForName:@"synth"
        contentWorld:WKContentWorld.pageWorld];
    [web stopLoading];
    [web removeFromSuperview];
}
