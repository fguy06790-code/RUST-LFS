// Seal Linux KDE Plasma Desktop Rice Layout Script
// Works on both KDE Plasma 5 and KDE Plasma 6 via PlasmaShell.evaluateScript:
//   - Custom Seal Linux logo-themed Arctic wallpaper on all screens
//   - Top macOS-style Global Menu Bar with Seal Linux Start Menu icon + centered clock + tray
//   - Bottom macOS-style floating dock (centered, dodge-windows) with Seal logo, pinned apps, & Trash
//   - Startup desktop widgets (Clock, CPU, Memory, Disk Usage) neatly aligned on the right

var SEAL_ICON = "/usr/share/pixmaps/seal-logo.png";
var SEAL_WALLPAPER = "/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg";

// 1. Apply Seal Linux wallpaper & add clean startup widgets to primary desktop
var allDesktops = desktops();
for (var i = 0; i < allDesktops.length; i++) {
    var d = allDesktops[i];
    d.wallpaperPlugin = "org.kde.image";
    d.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];
    d.writeConfig("Image", "file://" + SEAL_WALLPAPER);
    d.writeConfig("FillMode", 2); // Scaled & Cropped
}

if (allDesktops.length > 0) {
    var primary = allDesktops[0];
    var geom = screenGeometry(primary.screen);
    var w = (geom && geom.width) ? geom.width : 1920;
    var h = (geom && geom.height) ? geom.height : 1080;

    // Place clean semi-transparent widgets along the right column
    var wx = Math.max(60, w - 310);

    try {
        var clockW = primary.addWidget("org.kde.plasma.analogclock", wx, 56, 250, 250);
        if (clockW) {
            clockW.currentConfigGroup = ["Appearance"];
            clockW.writeConfig("showSecondHand", true);
        }
    } catch (e) {}

    try {
        var cpuW = primary.addWidget("org.kde.plasma.systemmonitor.cpu", wx, 326, 250, 170);
        if (cpuW) {
            cpuW.currentConfigGroup = ["Appearance"];
            cpuW.writeConfig("title", "CPU Load");
        }
    } catch (e) {}

    try {
        var memW = primary.addWidget("org.kde.plasma.systemmonitor.memory", wx, 514, 250, 170);
        if (memW) {
            memW.currentConfigGroup = ["Appearance"];
            memW.writeConfig("title", "Memory");
        }
    } catch (e) {}

    try {
        var diskW = primary.addWidget("org.kde.plasma.systemmonitor.diskusage", wx, 702, 250, 170);
        if (diskW) {
            diskW.currentConfigGroup = ["Appearance"];
            diskW.writeConfig("title", "Storage");
        }
    } catch (e) {}
}

// 2. Replace default panels with macOS-style Top Menu Bar + Bottom Floating Dock
var existingPanels = panels();
for (var p = 0; p < existingPanels.length; p++) {
    existingPanels[p].remove();
}

// --- Top macOS-style Global Menu Bar ---
var topBar = new Panel("org.kde.panel");
topBar.location = "top";
topBar.height = 28;
topBar.alignment = "center";
try { topBar.floating = false; } catch (e) {}

var topKickoff = topBar.addWidget("org.kde.plasma.kickoff");
topKickoff.currentConfigGroup = ["General"];
topKickoff.writeConfig("icon", SEAL_ICON);
topKickoff.writeConfig("menuLabel", "");

try { topBar.addWidget("org.kde.plasma.appmenu"); } catch (e) {}
topBar.addWidget("org.kde.plasma.panelspacer");

var topClock = topBar.addWidget("org.kde.plasma.digitalclock");
topClock.currentConfigGroup = ["Appearance"];
topClock.writeConfig("showDate", true);
topClock.writeConfig("dateFormat", "custom");
topClock.writeConfig("customDateFormat", "ddd MMM d");

topBar.addWidget("org.kde.plasma.panelspacer");
topBar.addWidget("org.kde.plasma.systemtray");
try { topBar.addWidget("org.kde.plasma.lock_logout"); } catch (e) {}

// --- Bottom macOS-style Floating Dock ---
var dock = new Panel("org.kde.panel");
dock.location = "bottom";
dock.height = 58;
dock.alignment = "center";
try { dock.floating = true; } catch (e) {}
try { dock.lengthMode = "fit"; } catch (e) {}
try { dock.hiding = "dodgewindows"; } catch (e) {
    try { dock.hiding = "windowsbelow"; } catch (e2) {}
}

// Fallback compact width for Plasma 5 where lengthMode="fit" is unavailable
var dockScreen = screenGeometry(dock.screen);
if (dockScreen && dockScreen.width) {
    var targetDockW = Math.min(680, Math.floor(dockScreen.width * 0.45));
    try {
        dock.minimumLength = Math.min(360, targetDockW);
        dock.maximumLength = targetDockW;
    } catch (e) {}
}

var dockKickoff = dock.addWidget("org.kde.plasma.kickoff");
dockKickoff.currentConfigGroup = ["General"];
dockKickoff.writeConfig("icon", SEAL_ICON);

var tasks = dock.addWidget("org.kde.plasma.icontasks");
tasks.currentConfigGroup = ["General"];
tasks.writeConfig("launchers", [
    "applications:org.kde.dolphin.desktop",
    "applications:org.kde.konsole.desktop",
    "applications:org.kde.discover.desktop",
    "applications:seal-store.desktop",
    "applications:systemsettings.desktop",
    "applications:sealinstall.desktop"
]);
tasks.writeConfig("indicateAudioStreams", true);

try { dock.addWidget("org.kde.plasma.trash"); } catch (e) {}
