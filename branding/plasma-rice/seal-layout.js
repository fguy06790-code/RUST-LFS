// Seal Linux Modern KDE Plasma 6 Desktop Layout Script
//   - Clean Seal Linux Arctic wallpaper (NO default desktop widgets; enable anytime via `seal-settings customize widgets on`)
//   - Floating Modern Pill Top Bar with Seal Crest Menu Launcher + Global App Menu + Single-Line Date/Clock + System Tray
//   - Centered Floating App Dock with transparent Seal Crest Launcher + genuine Papirus-Dark icons for all apps & Trash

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

// 2. Replace any default panel with Floating Pill Top Bar + Centered Floating App Dock
var existingPanels = panels();
for (var p = 0; p < existingPanels.length; p++) {
    existingPanels[p].remove();
}

// --- Modern Floating Pill Top Bar with Seal Menu Launcher ---
var topBar = new Panel;
topBar.location = "top";
topBar.height = 32;
topBar.alignment = "center";
try { topBar.floating = true; } catch (e) {}
try { topBar.lengthMode = "fill"; } catch (e) {}

var SEAL_FAVORITES = [
    "preferred://browser",
    "org.kde.dolphin.desktop",
    "org.kde.konsole.desktop",
    "seal-store.desktop",
    "seal-settings.desktop",
    "systemsettings.desktop",
    "org.kde.kate.desktop",
    "org.kde.spectacle.desktop",
    "sealinstall.desktop"
];

var topKickoff = topBar.addWidget("org.kde.plasma.kickoff");
topKickoff.currentConfigGroup = ["General"];
topKickoff.writeConfig("icon", SEAL_ICON);
topKickoff.writeConfig("favorites", SEAL_FAVORITES);
topKickoff.writeConfig("favoritesPortedToKAstats", false);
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
topClock.writeConfig("dateDisplayFormat", "BesideTime");
topClock.writeConfig("dateFormat", "custom");
topClock.writeConfig("customDateFormat", "ddd MMM d");

topBar.addWidget("org.kde.plasma.panelspacer");
topBar.addWidget("org.kde.plasma.systemtray");

// --- Bottom Centered Floating App Dock (100% Papirus Icons) ---
var dock = new Panel;
dock.location = "bottom";
dock.height = 56;
dock.alignment = "center";
try { dock.floating = true; } catch (e) {}
try { dock.lengthMode = "fit"; } catch (e) {}
try { dock.hiding = "none"; } catch (e) {}

var dockMenu = dock.addWidget("org.kde.plasma.kickoff");
dockMenu.currentConfigGroup = ["General"];
dockMenu.writeConfig("icon", SEAL_ICON);
dockMenu.writeConfig("favorites", SEAL_FAVORITES);
dockMenu.writeConfig("favoritesPortedToKAstats", false);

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
    "applications:sealinstall.desktop",
    "applications:seal-trash.desktop"
]);
tasks.writeConfig("indicateAudioStreams", true);
