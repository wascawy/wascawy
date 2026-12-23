// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "macmenu.h"

#import <AppKit/AppKit.h>

namespace {

// The Edit menu is the one with Undo (⌘Z): its title is translated.
bool isEditMenu(NSMenu *menu)
{
    for (NSMenuItem *item in menu.itemArray) {
        const NSEventModifierFlags mods
            = item.keyEquivalentModifierMask & NSEventModifierFlagDeviceIndependentFlagsMask;
        if ([item.keyEquivalent isEqualToString:@"z"] && mods == NSEventModifierFlagCommand)
            return true;
    }
    return false;
}

// Removes the items AppKit added to the Edit menu: every item Qt makes is a
// QCocoaNSMenuItem, AppKit's are plain NSMenuItems.
void tidyEditMenu()
{
    for (NSMenuItem *top in NSApp.mainMenu.itemArray) {
        NSMenu *menu = top.submenu;
        if (!menu || !isEditMenu(menu))
            continue;
        for (NSMenuItem *item in [menu.itemArray copy])
            if (![NSStringFromClass(item.class) containsString:@"QCocoaNSMenuItem"])
                [menu removeItem:item];
    }
}

} // namespace

void macMenuInstall()
{
    [NSUserDefaults.standardUserDefaults registerDefaults:@{
        @"NSDisabledDictationMenuItem": @YES,
        @"NSDisabledCharacterPaletteMenuItem": @YES,
    }];
    // AppKit adds the items once the menu bar is up, and may add them
    // again, so tidy up after start-up and whenever the menu bar is opened.
    dispatch_async(dispatch_get_main_queue(), ^{ tidyEditMenu(); });
    [NSNotificationCenter.defaultCenter addObserverForName:NSMenuDidBeginTrackingNotification
                                                    object:nil
                                                     queue:nil
                                                usingBlock:^(NSNotification *) { tidyEditMenu(); }];
}
