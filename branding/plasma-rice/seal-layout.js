// Seal Linux KDE Plasma 6 Desktop Layout Script
//   - Clean Seal Linux Arctic wallpaper (NO default desktop widgets; enable anytime via `seal-settings customize widgets on`)
//   - Top Menu Bar with Seal Application Launcher (Kickoff) + Global App Menu + Centered Date/Clock + System Tray
//   - Centered Floating App Dock with Seal Launcher, Google Chrome (default browser), Dolphin, Konsole,
//     Seal Store, System Settings, Seal Settings, Kate, VLC, Spectacle, Install Seal Linux, & Trash

var SEAL_ICON = "/usr/share/pixmaps/seal-logo.png";
var SEAL_WALLPAPER = "/usr/share/wallpapers/SealLinux/contents/images/1920x1080.jpg";

// 1. Apply Seal Linux wallpaper & ensure clean desktop (no default widgets)
var deskList = (typeof desktopsForActivity === "function" && typeof currentActivity === "function")
    ? desktopsForActivity(currentActivity())
    : desktops();

for (var i = 0; i < deskList.length; i++) {
    var d = deskList[i];
    d.wallpaperPlugin = "org.kde.image";
    d.currentConfigGroup = ["Wallpaper", "org.kde.image", "General"];
    d.writeConfig("Image", "file://" + SEAL_WALLPAPER);
    d.writeConfig("FillMode", 2);
}

// 2. Replace any default panel with Top Menu Launcher Bar + Bottom Floating App Dock
var existingPanels = panels();
for (var p = 0; p < existingPanels.length; p++) {
    existingPanels[p].remove();
}

// --- Top Menu Bar with Seal Menu Launcher ---
var topBar = new Panel;
topBar.location = "top";
topBar.height = 30;
topBar.alignment = "center";
try { topBar.floating = false; } catch (e) {}
try { topBar.lengthMode = "fill"; } catch (e) {}

var topKickoff = topBar.addWidget("org.kde.plasma.kickoff");
topKickoff.currentConfigGroup = ["General"];
topKickoff.writeConfig("icon", SEAL_ICON);
topKickoff.writeConfig("favoritesPortedToKAstats", true);
topKickoff.writeConfig("systemApplications", [
    "systemsettings.desktop",
    "seal-settings.desktop",
    "org.kde.kinfocenter.desktop"
]);

try { topBar.addWidget("org.kde.plasma.appmenu"); } catch (e) {}
topBar.addWidget("org.kde.plasma.panelspacer");

var topClock = topBar.addWidget("org.kde.plasma.digitalclock");
topClock.currentConfigGroup = ["Appearance"];
topClock.writeConfig("showDate", true);
topClock.writeConfig("dateFormat", "custom");
topClock.writeConfig("customDateFormat", "ddd MMM d");

topBar.addWidget("org.kde.plasma.panelspacer");
topBar.addWidget("org.kde.plasma.systemtray");

// --- Bottom Centered Floating App Dock ---
var dock = new Panel;
dock.location = "bottom";
dock.height = 58;
dock.alignment = "center";
try { dock.floating = true; } catch (e) {}
try { dock.lengthMode = "fit"; } catch (e) {}
try { dock.hiding = "none"; } catch (e) {}

var dockMenu = dock.addWidget("org.kde.plasma.kickoff");
dockMenu.currentConfigGroup = ["General"];
dockMenu.writeConfig("icon", SEAL_ICON);

try { dock.addWidget("org.kde.plasma.marginsseparator"); } catch (e) {}

var tasks = dock.addWidget("org.kde.plasma.icontasks");
tasks.currentConfigGroup = ["General"];
tasks.writeConfig("launchers", [
    "applications:google-chrome.desktop",
    "applications:org.kde.dolphin.desktop",
    "applications:org.kde.konsole.desktop",
    "applications:seal-store.desktop",
    "applications:systemsettings.desktop",
    "applications:seal-settings.desktop",
    "applications:org.kde.kate.desktop",
    "applications:vlc.desktop",
    "applications:org.kde.spectacle.desktop",
    "applications:sealinstall.desktop"
]);
tasks.writeConfig("indicateAudioStreams", true);

try { dock.addWidget("org.kde.plasma.marginsseparator"); } catch (e) {}
try { dock.addWidget("org.kde.plasma.trash"); } catch (e) {}
