/*
 * This file is part of modulo.
 *
 * Copyright (C) 2020-2021 Federico Terzi
 *
 * modulo is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * modulo is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with modulo.  If not, see <https://www.gnu.org/licenses/>.
 */

#import <AppKit/AppKit.h>

void ActivateApp() {
    [[NSRunningApplication currentApplication] activateWithOptions:(NSApplicationActivateAllWindows | NSApplicationActivateIgnoringOtherApps)];
}

void ActivateWindow(NSWindow * window) {
    // A non-activating panel takes keyboard focus without deactivating the
    // frontmost app, e.g. Finder keeps its rename field open.
    if ([window isKindOfClass:[NSPanel class]]) {
        window.styleMask |= NSWindowStyleMaskNonactivatingPanel;
        window.hidesOnDeactivate = NO;
        [window makeKeyAndOrderFront:nil];
    } else {
        ActivateApp();
    }
}

void SetWindowStyles(NSWindow * window) {
    window.titleVisibility = NSWindowTitleHidden;
	window.styleMask &= ~NSWindowStyleMaskTitled;
    window.movableByWindowBackground = true;
}