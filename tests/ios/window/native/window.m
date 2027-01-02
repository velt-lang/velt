// The app, its scene and its window.
//
// - UIApplicationMain owns the first thread and never returns
//   (developer.apple.com/documentation/uikit/uiapplicationmain(_:_:_:_:)), so it is what
//   `ForeignLoop.run` runs.
// - The window belongs to a scene: an app built with a current SDK has to have the scene life cycle
//   (developer.apple.com/documentation/technotes/tn3187-migrating-to-the-uikit-scene-based-life-cycle).

#import <UIKit/UIKit.h>
#include <crt_externs.h>
#include <stdio.h>

#include "native/window.h"

static UIWindow *window;
static UIColor *color;

// Built without reference counting by the compiler (ARC): what stays is retained by hand.
void window_color(int32_t red, int32_t green, int32_t blue) {
    [color release];
    color = [[UIColor alloc] initWithRed:red / 255.0 green:green / 255.0 blue:blue / 255.0 alpha:1];
    window.rootViewController.view.backgroundColor = color;
}

@interface WindowScene : UIResponder <UIWindowSceneDelegate>
@end

@implementation WindowScene
- (void)scene:(UIScene *)scene
    willConnectToSession:(UISceneSession *)session
                 options:(UISceneConnectionOptions *)options {
    window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
    window.rootViewController = [[UIViewController new] autorelease];
    window.rootViewController.view.backgroundColor = color;
    [window makeKeyAndVisible];
    fputs("the window is there\n", stderr);
}
@end

@interface WindowApp : UIResponder <UIApplicationDelegate>
@end

@implementation WindowApp
- (UISceneConfiguration *)application:(UIApplication *)application
    configurationForConnectingSceneSession:(UISceneSession *)session
                                   options:(UISceneConnectionOptions *)options {
    UISceneConfiguration *scene =
        [[[UISceneConfiguration alloc] initWithName:nil sessionRole:session.role] autorelease];
    scene.delegateClass = [WindowScene class];
    return scene;
}
@end

int32_t window_run(void) {
    @autoreleasepool {
        return UIApplicationMain(*_NSGetArgc(), *_NSGetArgv(), nil,
                                 NSStringFromClass([WindowApp class]));
    }
}
