#!/usr/bin/env python3
"""
Builds the self-contained 60 FPS HTML5 Showcase Player (`showcase/seal-linux-showcase.html`)
embedding the exact Seal Linux logo (`branding/seal-logo.jpg`), Arctic wallpaper
(`branding/seal-wallpaper.jpg`), and all 12 official Papirus SVG icons from
https://github.com/PapirusDevelopmentTeam/papirus-icon-theme.
"""

import base64
import ctypes
import json
import re
import sys
from pathlib import Path

libgdk = ctypes.CDLL("libgdk_pixbuf-2.0.so.0")
libglib = ctypes.CDLL("libglib-2.0.so.0")
libgobj = ctypes.CDLL("libgobject-2.0.so.0")

libgdk.gdk_pixbuf_new_from_file_at_scale.argtypes = [ctypes.c_char_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
libgdk.gdk_pixbuf_new_from_file_at_scale.restype = ctypes.c_void_p
libgdk.gdk_pixbuf_save_to_bufferv.argtypes = [
    ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_size_t),
    ctypes.c_char_p, ctypes.POINTER(ctypes.c_char_p), ctypes.POINTER(ctypes.c_char_p), ctypes.c_void_p
]
libgdk.gdk_pixbuf_save_to_bufferv.restype = ctypes.c_int
libglib.g_free.argtypes = [ctypes.c_void_p]
libgobj.g_object_unref.argtypes = [ctypes.c_void_p]


def jpeg_data_uri(path: Path, w: int, h: int, preserve: int, quality: int) -> str:
    pb = libgdk.gdk_pixbuf_new_from_file_at_scale(str(path).encode("utf-8"), w, h, preserve, None)
    if not pb:
        raise RuntimeError(f"failed loading {path}")
    buf, sz = ctypes.c_void_p(), ctypes.c_size_t()
    keys = (ctypes.c_char_p * 2)(b"quality", None)
    vals = (ctypes.c_char_p * 2)(str(quality).encode("ascii"), None)
    ok = libgdk.gdk_pixbuf_save_to_bufferv(pb, ctypes.byref(buf), ctypes.byref(sz), b"jpeg", keys, vals, None)
    if not ok:
        libgobj.g_object_unref(pb)
        raise RuntimeError(f"failed encoding {path}")
    raw = ctypes.string_at(buf.value, sz.value)
    libglib.g_free(buf)
    libgobj.g_object_unref(pb)
    return "data:image/jpeg;base64," + base64.b64encode(raw).decode("ascii")


def svg_data_uri(path: Path) -> str:
    text = re.sub(r"\s+", " ", path.read_text(encoding="utf-8")).strip()
    return "data:image/svg+xml;base64," + base64.b64encode(text.encode("utf-8")).decode("ascii")


HTML_TEMPLATE = """<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Seal Linux 1.0 — Showcase Video (Papirus-Dark &amp; Seal Logo)</title>
  <script src="https://www.gstatic.com/antigravity/web/dev/tailwindcss.min.js"></script>
</head>
<body class="bg-transparent text-[var(--foreground)] antialiased p-0 m-0">
  <div class="py-1.5 space-y-2 select-none">
    <div class="relative w-full overflow-hidden rounded-lg border border-[var(--card-border)]" style="background:#070d18;">
      <canvas id="stage" width="960" height="540" class="block w-full h-auto" style="max-height:332px;object-fit:contain;"></canvas>
    </div>

    <div class="flex items-center gap-2 text-xs">
      <button id="btnPlay" type="button" class="px-2.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--foreground)] hover:opacity-90 font-medium cursor-pointer">
        Pause
      </button>
      <button id="btnRestart" type="button" class="px-2 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] hover:text-[var(--foreground)] cursor-pointer" title="Restart">
        ↺
      </button>
      <span id="timeLabel" class="font-mono tabular-nums text-[var(--muted-foreground)] whitespace-nowrap">00:00 / 00:24</span>
      <input id="scrubber" type="range" min="0" max="2400" value="0" class="flex-1 min-w-0 accent-[var(--primary)] cursor-pointer" />
      <button id="btnSpeed" type="button" class="px-2 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] hover:text-[var(--foreground)] font-mono cursor-pointer">
        1.0x
      </button>
      <button id="btnExport" type="button" class="px-2.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--primary)] text-[var(--primary-foreground)] hover:opacity-90 font-medium whitespace-nowrap cursor-pointer">
        Export .webm
      </button>
    </div>

    <div id="chapters" class="grid grid-cols-6 gap-1.5 text-xs">
      <button data-scene="0" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">1. SealBoot</button>
      <button data-scene="1" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">2. Installer</button>
      <button data-scene="2" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">3. Desktop</button>
      <button data-scene="3" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">4. Neofetch</button>
      <button data-scene="4" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">5. Stores</button>
      <button data-scene="5" type="button" class="chap-btn px-1.5 py-1 rounded-md border border-[var(--card-border)] bg-[var(--card)] text-[var(--muted-foreground)] truncate cursor-pointer">6. Win32</button>
    </div>
  </div>

  <script>
    const ASSETS = __ASSETS_JSON__;
    const imgs = {};
    for (const [k, uri] of Object.entries(ASSETS)) {
      const im = new Image();
      im.src = uri;
      imgs[k] = im;
    }

    const canvas = document.getElementById('stage');
    const ctx = canvas.getContext('2d');
    const W = 960, H = 540, DURATION = 24.0;

    let playTime = 0;
    let playing = true;
    let speed = 1.0;
    let lastTs = performance.now();
    let recording = false;

    const btnPlay = document.getElementById('btnPlay');
    const btnRestart = document.getElementById('btnRestart');
    const btnSpeed = document.getElementById('btnSpeed');
    const btnExport = document.getElementById('btnExport');
    const scrubber = document.getElementById('scrubber');
    const timeLabel = document.getElementById('timeLabel');
    const chapBtns = Array.from(document.querySelectorAll('.chap-btn'));

    const clamp01 = x => Math.max(0, Math.min(1, x));
    const easeOut = t => 1 - Math.pow(1 - clamp01(t), 3);
    const easeIO = t => { t = clamp01(t); return t * t * (3 - 2 * t); };

    function rr(x, y, w, h, r) {
      r = Math.min(r, w / 2, h / 2);
      ctx.beginPath();
      ctx.moveTo(x + r, y);
      ctx.arcTo(x + w, y, x + w, y + h, r);
      ctx.arcTo(x + w, y + h, x, y + h, r);
      ctx.arcTo(x, y + h, x, y, r);
      ctx.arcTo(x, y, x + w, y, r);
      ctx.closePath();
    }

    function fillRR(x, y, w, h, r, fill, stroke, lw = 1.2) {
      rr(x, y, w, h, r);
      if (fill) { ctx.fillStyle = fill; ctx.fill(); }
      if (stroke) { ctx.strokeStyle = stroke; ctx.lineWidth = lw; ctx.stroke(); }
    }

    function drawIcon(name, x, y, sz) {
      const im = imgs[name];
      if (im && im.complete && im.naturalWidth > 0) {
        ctx.drawImage(im, x, y, sz, sz);
      }
    }

    function drawSealLogoSquare(x, y, sz, radius = 12, glow = 0) {
      ctx.save();
      if (glow > 0.01) {
        const cx = x + sz / 2, cy = y + sz / 2;
        const g = ctx.createRadialGradient(cx, cy, sz * 0.25, cx, cy, sz * 0.85);
        g.addColorStop(0, `rgba(0, 229, 255, ${0.36 * glow})`);
        g.addColorStop(1, 'rgba(0, 229, 255, 0)');
        ctx.fillStyle = g;
        ctx.beginPath(); ctx.arc(cx, cy, sz * 0.85, 0, Math.PI * 2); ctx.fill();
      }
      rr(x, y, sz, sz, radius);
      ctx.clip();
      const im = imgs.logo;
      if (im && im.complete && im.naturalWidth > 0) ctx.drawImage(im, x, y, sz, sz);
      ctx.restore();
      fillRR(x, y, sz, sz, radius, null, 'rgba(0, 229, 255, 0.65)', 1.4);
    }

    function drawHexLogo(cx, cy, rad, glow = 1.0) {
      ctx.save();
      const g = ctx.createRadialGradient(cx, cy, rad * 0.35, cx, cy, rad * 1.5);
      g.addColorStop(0, `rgba(0, 229, 255, ${0.38 * glow})`);
      g.addColorStop(1, 'rgba(0, 229, 255, 0)');
      ctx.fillStyle = g;
      ctx.beginPath(); ctx.arc(cx, cy, rad * 1.5, 0, Math.PI * 2); ctx.fill();

      const hex = (r) => {
        ctx.beginPath();
        for (let i = 0; i < 6; i++) {
          const a = (Math.PI / 180) * (60 * i - 90);
          const px = cx + r * Math.cos(a), py = cy + r * Math.sin(a);
          i === 0 ? ctx.moveTo(px, py) : ctx.lineTo(px, py);
        }
        ctx.closePath();
      };
      ctx.save();
      hex(rad);
      ctx.clip();
      const im = imgs.logo;
      if (im && im.complete && im.naturalWidth > 0) {
        const s = rad * 2.55;
        ctx.drawImage(im, cx - s / 2, cy - s / 2, s, s);
      }
      ctx.restore();
      hex(rad);
      ctx.strokeStyle = 'rgba(0, 229, 255, 0.92)';
      ctx.lineWidth = 2.0;
      ctx.stroke();
      ctx.restore();
    }

    function drawCircleLogo(cx, cy, rad) {
      ctx.save();
      ctx.beginPath(); ctx.arc(cx, cy, rad, 0, Math.PI * 2); ctx.clip();
      const im = imgs.logo;
      if (im && im.complete && im.naturalWidth > 0) {
        const s = rad * 2.65;
        ctx.drawImage(im, cx - s / 2, cy - s / 2, s, s);
      }
      ctx.restore();
      ctx.beginPath(); ctx.arc(cx, cy, rad, 0, Math.PI * 2);
      ctx.strokeStyle = 'rgba(92, 230, 250, 0.88)';
      ctx.lineWidth = 1.3;
      ctx.stroke();
    }

    function drawDesktopChrome(tGlobal, hoverIdx = -1, activeIdx = -1, showWidgets = 1) {
      const wp = imgs.wallpaper;
      if (wp && wp.complete && wp.naturalWidth > 0) {
        ctx.drawImage(wp, 0, 0, W, H);
      } else {
        ctx.fillStyle = '#070e1c'; ctx.fillRect(0, 0, W, H);
      }
      const vig = ctx.createLinearGradient(0, 0, 0, H);
      vig.addColorStop(0, 'rgba(7, 15, 30, 0.36)');
      vig.addColorStop(0.5, 'rgba(7, 15, 30, 0.08)');
      vig.addColorStop(1, 'rgba(7, 15, 30, 0.46)');
      ctx.fillStyle = vig; ctx.fillRect(0, 0, W, H);

      // macOS Top Global Menu Bar
      ctx.fillStyle = 'rgba(12, 22, 40, 0.82)';
      ctx.fillRect(0, 0, W, 28);
      ctx.fillStyle = 'rgba(92, 225, 230, 0.26)';
      ctx.fillRect(0, 27.2, W, 0.8);

      drawCircleLogo(18, 14, 9.5);
      ctx.font = 'bold 12px system-ui, sans-serif'; ctx.fillStyle = '#eef9ff';
      ctx.fillText('Seal Linux', 34, 18);
      ctx.font = '11.5px system-ui, sans-serif'; ctx.fillStyle = 'rgba(200, 224, 242, 0.84)';
      ctx.fillText('File    Edit    View    Tools    Window', 112, 18);
      ctx.font = 'bold 12px system-ui, sans-serif'; ctx.fillStyle = '#e8f7ff';
      ctx.textAlign = 'center'; ctx.fillText('Sun Nov 22   13:05', W / 2, 18);
      ctx.textAlign = 'right'; ctx.font = '11px system-ui, sans-serif'; ctx.fillStyle = '#a8ecfa';
      ctx.fillText('Papirus-Dark  •  zram  •  100%', W - 14, 18);
      ctx.textAlign = 'left';

      // Right-column startup widgets
      if (showWidgets > 0.01) {
        const wx = W - 216 + (1 - showWidgets) * 240;
        fillRR(wx, 44, 198, 76, 14, 'rgba(12, 24, 44, 0.80)', 'rgba(0, 229, 255, 0.30)', 1);
        ctx.font = 'bold 31px system-ui, sans-serif'; ctx.fillStyle = '#f0fcff';
        ctx.fillText('13:05', wx + 16, 84);
        ctx.font = 'bold 10px system-ui, sans-serif'; ctx.fillStyle = '#5ce1e6';
        ctx.fillText('ARCTIC FROST  •  PLASMA 6', wx + 16, 106);

        fillRR(wx, 130, 198, 86, 14, 'rgba(12, 24, 44, 0.80)', 'rgba(0, 229, 255, 0.28)', 1);
        const cpu = (1.6 + 0.5 * Math.sin(tGlobal * 2.2)).toFixed(1);
        ctx.font = 'bold 11px system-ui, sans-serif'; ctx.fillStyle = '#bddaf0';
        ctx.fillText('CPU • i7-12700K', wx + 14, 150);
        ctx.fillStyle = '#00e5ff'; ctx.textAlign = 'right';
        ctx.fillText(cpu + '%', wx + 184, 150); ctx.textAlign = 'left';
        ctx.beginPath();
        for (let i = 0; i < 28; i++) {
          const sx = wx + 14 + i * 6.3;
          const sy = 202 - (10 + 9 * Math.sin(tGlobal * 3 + i * 0.45) + 4 * Math.cos(i * 0.9));
          i === 0 ? ctx.moveTo(sx, sy) : ctx.lineTo(sx, sy);
        }
        ctx.strokeStyle = '#00e5ff'; ctx.lineWidth = 1.8; ctx.stroke();

        fillRR(wx, 226, 198, 66, 14, 'rgba(12, 24, 44, 0.80)', 'rgba(0, 229, 255, 0.28)', 1);
        ctx.font = 'bold 10.5px system-ui, sans-serif'; ctx.fillStyle = '#bddaf0';
        ctx.fillText('MEMORY • BALOO OFF', wx + 14, 244);
        ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#eefbff';
        ctx.fillText('418 MiB / 15.8 GiB', wx + 14, 263);
        fillRR(wx + 14, 274, 170, 7, 3.5, 'rgba(255,255,255,0.12)');
        fillRR(wx + 14, 274, 24, 7, 3.5, '#00e5ff');

        fillRR(wx, 302, 198, 66, 14, 'rgba(12, 24, 44, 0.80)', 'rgba(0, 229, 255, 0.28)', 1);
        ctx.font = 'bold 10.5px system-ui, sans-serif'; ctx.fillStyle = '#bddaf0';
        ctx.fillText('NVMe STORAGE • zstd', wx + 14, 320);
        ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#5cf2be';
        ctx.fillText('954 GiB Free', wx + 14, 339);
        fillRR(wx + 14, 350, 170, 7, 3.5, 'rgba(255,255,255,0.12)');
        fillRR(wx + 14, 350, 32, 7, 3.5, '#46ebba');
      }

      // Floating macOS Bottom Dock with ACTUAL Papirus Icons + Seal Menu Logo
      const items = [
        ['Seal Menu', null],
        ['Dolphin', 'dolphin'],
        ['Konsole', 'konsole'],
        ['Discover', 'discover'],
        ['Seal Store', 'sealstore'],
        ['Settings', 'settings'],
        ['Installer', 'installer'],
        ['Trash', 'trash'],
      ];
      const dockW = items.length * 50 + 24;
      const dockX = (W - dockW) / 2, dockY = H - 64;
      fillRR(dockX, dockY, dockW, 52, 18, 'rgba(12, 24, 44, 0.80)', 'rgba(92, 225, 230, 0.36)', 1.1);

      items.forEach(([lbl, iconKey], idx) => {
        const dist = hoverIdx >= 0 ? Math.abs(idx - hoverIdx) : 99;
        const bump = Math.max(0, 1 - dist * 0.65);
        const sz = 38 + 14 * bump;
        const ix = dockX + 12 + idx * 50 + (50 - sz) / 2;
        const iy = dockY + (52 - sz) / 2 - 11 * bump;
        if (!iconKey) {
          drawCircleLogo(ix + sz / 2, iy + sz / 2, sz * 0.47);
        } else {
          drawIcon(iconKey, ix, iy, sz);
        }
        if (idx === activeIdx) {
          ctx.fillStyle = '#00f0ff';
          ctx.beginPath(); ctx.arc(ix + sz / 2, dockY + 47.5, 2.3, 0, Math.PI * 2); ctx.fill();
        }
        if (bump > 0.55) {
          fillRR(ix + sz / 2 - 39, iy - 22, 78, 17, 6, 'rgba(8,18,34,0.92)');
          ctx.font = 'bold 10px system-ui, sans-serif'; ctx.fillStyle = '#e0faff';
          ctx.textAlign = 'center'; ctx.fillText(lbl, ix + sz / 2, iy - 10); ctx.textAlign = 'left';
        }
      });
    }

    function drawWindow(x, y, w, h, title, iconKey = null) {
      fillRR(x + 4, y + 6, w, h, 12, 'rgba(0,0,0,0.42)');
      fillRR(x, y, w, h, 12, 'rgba(14, 24, 44, 0.94)', 'rgba(0, 229, 255, 0.44)', 1.2);
      fillRR(x, y, w, 28, 12, 'rgba(22, 38, 64, 0.96)');
      ctx.fillStyle = 'rgba(22, 38, 64, 0.96)'; ctx.fillRect(x, y + 16, w, 12);
      ['#fa6159', '#fabd38', '#33d175'].forEach((c, i) => {
        ctx.fillStyle = c; ctx.beginPath(); ctx.arc(x + 16 + i * 16, y + 14, 5, 0, Math.PI * 2); ctx.fill();
      });
      let tx = x + 64;
      if (iconKey) { drawIcon(iconKey, x + 62, y + 5, 18); tx = x + 86; }
      ctx.font = 'bold 12px system-ui, sans-serif'; ctx.fillStyle = '#dcf2ff';
      ctx.fillText(title, tx, y + 18);
    }

    function drawBadge(num, label) {
      fillRR(14, H - 34, 214, 23, 11.5, 'rgba(10, 20, 36, 0.84)', 'rgba(0, 229, 255, 0.44)', 1);
      ctx.font = 'bold 11px system-ui, sans-serif'; ctx.fillStyle = '#c8f5ff';
      ctx.fillText(`0${num}/06  •  ${label}`, 24, H - 19);
    }

    function drawCursor(x, y) {
      ctx.save(); ctx.translate(x, y);
      ctx.beginPath();
      ctx.moveTo(0, 0); ctx.lineTo(0, 17); ctx.lineTo(4.5, 13);
      ctx.lineTo(8.2, 20); ctx.lineTo(10.8, 18.6); ctx.lineTo(7.2, 11.8);
      ctx.lineTo(12.8, 11.8); ctx.closePath();
      ctx.fillStyle = '#ffffff'; ctx.fill();
      ctx.strokeStyle = '#081424'; ctx.lineWidth = 1.2; ctx.stroke();
      ctx.restore();
    }

    function renderFrame(tGlobal) {
      const scene = Math.min(5, Math.floor(tGlobal / 4.0));
      const t = tGlobal - scene * 4.0;

      if (scene === 0) {
        const bg = ctx.createLinearGradient(0, 0, 0, H);
        bg.addColorStop(0, '#070f1f'); bg.addColorStop(1, '#0d1c33');
        ctx.fillStyle = bg; ctx.fillRect(0, 0, W, H);
        drawHexLogo(W / 2, 114, 58, 0.8 + 0.2 * Math.sin(t * 4));
        ctx.textAlign = 'center';
        ctx.font = 'bold 24px system-ui, sans-serif'; ctx.fillStyle = '#f0fcff';
        ctx.fillText('SEAL LINUX  •  SealBoot UEFI 2.10', W / 2, 208);
        ctx.font = '12.5px ui-monospace, monospace'; ctx.fillStyle = '#5ce1e6';
        ctx.fillText('Custom #![no_std] x86_64 Rust Bootloader (BOOTX64.EFI)', W / 2, 232);
        ctx.textAlign = 'left';

        const entries = [
          ['Seal Linux 1.0  (KDE Plasma Lite • Linux EFI Stub)', 'root=LABEL=SEAL_ROOT zram=on quiet splash'],
          ['Seal Linux 1.0  (Minimal Console / Recovery)', 'root=LABEL=SEAL_ROOT single'],
          ['Windows Boot Manager  (Dual-Boot Chainload)', '\\\\EFI\\\\Microsoft\\\\Boot\\\\bootmgfw.efi'],
        ];
        const sel = (t < 1.2 || t >= 2.2) ? 0 : 2;
        entries.forEach(([title, sub], i) => {
          const ey = 262 + i * 56, isSel = i === sel;
          fillRR(180, ey, 600, 46, 10, isSel ? 'rgba(0, 88, 118, 0.56)' : 'rgba(18, 31, 54, 0.72)', isSel ? '#00ebff' : 'rgba(72,115,158,0.28)', isSel ? 1.6 : 1);
          ctx.font = 'bold 14px system-ui, sans-serif'; ctx.fillStyle = '#f5fdff';
          ctx.fillText((isSel ? '▸  ' : '    ') + title, 198, ey + 20);
          ctx.font = '11px ui-monospace, monospace'; ctx.fillStyle = '#a4d9f5';
          ctx.fillText('     ' + sub, 198, ey + 37);
        });
        ctx.textAlign = 'center';
        ctx.font = 'bold 13px ui-monospace, monospace'; ctx.fillStyle = '#5cf5c8';
        const rem = Math.max(0, Math.ceil(3.4 - t));
        const msg = sel === 2 ? 'Dual-Boot Ready: Windows Boot Manager detected on ESP' : (t < 3.3 ? `Auto-booting Seal Linux 1.0 in ${rem}s...` : 'Loading Linux EFI Stub (/vmlinuz-seal)...');
        ctx.fillText(msg, W / 2, 456);
        ctx.font = '11.5px ui-monospace, monospace'; ctx.fillStyle = '#94bddb';
        ctx.fillText('[↑/↓] Select   [Enter] Boot   [R] Reboot   [S] UEFI Firmware', W / 2, 482);
        ctx.textAlign = 'left';
        drawBadge(1, 'SealBoot Rust UEFI');
      } else if (scene === 1) {
        ctx.fillStyle = '#091221'; ctx.fillRect(0, 0, W, H);
        drawWindow(90, 38, 780, 446, 'sealinstall 0.1.0  —  Seal Linux System Installer (Rust)', 'installer');
        drawCircleLogo(134, 98, 22);
        ctx.font = 'bold 19px system-ui, sans-serif'; ctx.fillStyle = '#f0fcff';
        ctx.fillText('Choose Installation Target Mode', 170, 96);
        ctx.font = '12px system-ui, sans-serif'; ctx.fillStyle = '#9ecceb';
        ctx.fillText('Zero-dependency Rust installer with Erase-Disk, Partition Dual-Boot & Image modes', 170, 115);

        const dual = t >= 1.1;
        [
          ['[1]  Erase Entire Disk  (GPT + 512M EFI + Root)', 'Wipes target drive (/dev/nvme0n1) for a dedicated Seal Linux install', !dual],
          ['[2]  Install Into Partition / Dual-Boot  (Safe)', 'Installs into /dev/nvme0n1p5 • Preserves Windows EFI • format_efi=false', dual],
        ].forEach(([title, desc, active], i) => {
          const my = 138 + i * 74;
          fillRR(120, my, 720, 62, 10, active ? 'rgba(0, 88, 112, 0.45)' : 'rgba(20, 33, 56, 0.82)', active ? '#00ebff' : 'rgba(76,112,148,0.32)', active ? 1.6 : 1);
          ctx.font = 'bold 14px system-ui, sans-serif'; ctx.fillStyle = '#f2fdff';
          ctx.fillText((active ? '●  ' : '○  ') + title, 138, my + 24);
          ctx.font = '11.2px ui-monospace, monospace'; ctx.fillStyle = active ? '#94ebd6' : '#a4c7e0';
          ctx.fillText('     ' + desc, 138, my + 45);
        });

        [['Bootloader', 'sealboot (UEFI)'], ['Icon Theme', 'Papirus-Dark ✓'], ['Swap', 'zram (Compressed)'], ['Desktop', 'Plasma 6 Arctic']].forEach(([k, v], i) => {
          const sx = 120 + i * 183;
          fillRR(sx, 298, 171, 56, 8, 'rgba(20, 36, 61, 0.86)', 'rgba(92,225,230,0.26)', 1);
          ctx.font = '11px system-ui, sans-serif'; ctx.fillStyle = '#99c7e6'; ctx.fillText(k, sx + 12, 317);
          ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#5cf5cc'; ctx.fillText(v, sx + 12, 339);
        });

        const prog = easeIO((t - 1.5) / 2.2);
        fillRR(120, 376, 720, 82, 10, 'rgba(10, 20, 38, 0.92)', 'rgba(0,229,255,0.30)', 1);
        const st = prog < 0.05 ? 'Ready to install (preserving Windows Boot Manager)...'
          : prog < 0.55 ? 'Formatting /dev/nvme0n1p5 (ext4) & syncing Seal base...'
          : prog < 0.96 ? 'Installing SealBoot EFI + Papirus-Dark + Arctic Plasma Rice...'
          : 'Installation complete! Ready to boot Seal Linux 1.0 ✓';
        ctx.font = '12px ui-monospace, monospace'; ctx.fillStyle = '#dcf5ff'; ctx.fillText(st, 138, 400);
        fillRR(138, 418, 684, 14, 7, 'rgba(255,255,255,0.10)');
        fillRR(138, 418, Math.max(14, 684 * prog), 14, 7, '#00e5ff');
        ctx.font = 'bold 12px ui-monospace, monospace'; ctx.fillStyle = '#5cf5cc';
        ctx.fillText(Math.round(prog * 100) + '%', 788, 449);
        drawBadge(2, 'sealinstall Dual-Boot');
      } else if (scene === 2) {
        const slide = easeOut(t / 1.1);
        const sweep = easeIO((t - 0.8) / 2.6);
        const hIdx = t < 0.8 ? -1 : 0.5 + sweep * 5.6;
        drawDesktopChrome(tGlobal, hIdx, -1, slide);

        const a = easeOut(t / 0.9);
        ctx.save(); ctx.globalAlpha = a;
        fillRR(38, 52, 438, 114, 16, 'rgba(12, 25, 46, 0.78)', 'rgba(0,229,255,0.38)', 1.1);
        drawSealLogoSquare(54, 67, 84, 14, 0.45 * a);
        ctx.font = 'bold 18px system-ui, sans-serif'; ctx.fillStyle = '#f2fdff';
        ctx.fillText('Welcome to Seal Linux 1.0', 154, 88);
        ctx.font = '12.5px system-ui, sans-serif'; ctx.fillStyle = '#5ce1e6';
        ctx.fillText('KDE Plasma 6  •  Papirus-Dark Icons', 154, 111);
        ctx.font = '11.2px system-ui, sans-serif'; ctx.fillStyle = '#c2e0f5';
        ctx.fillText('macOS Global Bar + Floating Dock + Widgets', 154, 134);
        ctx.restore();
        if (t >= 0.7) drawCursor(282 + sweep * 318, H - 36 - 10 * Math.sin(sweep * Math.PI));
        drawBadge(3, 'Arctic Desktop');
      } else if (scene === 3) {
        drawDesktopChrome(tGlobal, -1, 2, 1);
        const pop = easeOut(t / 0.45);
        const wx = 40, wy = 44 + (1 - pop) * 28;
        drawWindow(wx, wy, 682, 414, 'mrseal@seal-linux:~  —  Konsole', 'konsole');
        const cmd = 'neofetch';
        const typed = cmd.slice(0, Math.floor(clamp01(t / 0.65) * cmd.length));
        ctx.font = 'bold 13px ui-monospace, monospace'; ctx.fillStyle = '#5cf5cc';
        ctx.fillText(`mrseal@seal-linux:~$ ${typed}${t < 0.8 ? '█' : ''}`, wx + 18, wy + 52);

        if (t >= 0.85) {
          // ACTUAL SEAL LINUX LOGO IMAGE IN NEOFETCH!
          drawSealLogoSquare(wx + 22, wy + 68, 178, 14, 0.5 * easeOut((t - 0.85) / 0.35));
          const info = [
            ['mrseal@seal-linux', '', true],
            ['OS:', 'Seal Linux 1.0 (LFS + Rust)', false],
            ['Kernel:', 'Linux 6.12.x-seal x86_64', false],
            ['Packages:', '7 Rust crates (seal pkg)', false],
            ['DE / WM:', 'KDE Plasma 6 / KWin (Arctic)', false],
            ['Icons:', 'Papirus-Dark [Papirus]', false],
            ['CPU:', 'Intel i7-12700K (20) @ 5.0GHz', false],
            ['Memory:', '418 MiB / 15.8 GiB (zram)', false],
            ['Win32:', 'peloader + LiberNT DLLs', false],
          ];
          info.forEach(([k, v, hdr], i) => {
            const iy = wy + 80 + i * 18.5;
            ctx.font = hdr ? 'bold 13px ui-monospace, monospace' : 'bold 12px ui-monospace, monospace';
            ctx.fillStyle = hdr ? '#5cf5d1' : '#00e5ff';
            ctx.fillText(k, wx + 224, iy);
            if (!hdr) { ctx.font = '12px ui-monospace, monospace'; ctx.fillStyle = '#e6f5ff'; ctx.fillText(v, wx + 306, iy); }
          });
          ['#0f1c33','#00e5ff','#5cf5cc','#338ffa','#f0852e','#f0faff'].forEach((c, i) => fillRR(wx + 224 + i * 26, wy + 238, 20, 11, 3, c));
        }
        if (t >= 1.9) {
          ctx.font = 'bold 12.5px ui-monospace, monospace'; ctx.fillStyle = '#5cf5cc';
          ctx.fillText('mrseal@seal-linux:~$ seal list', wx + 18, wy + 276);
          const pkgs = [
            'seal          0.1.0   Zero-dep LFS package manager (.seal.tar.xz)',
            'sealinstall   0.1.0   Erase-disk & dual-boot partition installer',
            'sealboot      0.1.0   #![no_std] Rust UEFI 2.10 bootloader',
            'sealflash     0.1.0   Bootable USB creator (Linux + Windows .exe)',
            'seal-store    0.1.0   Flathub + seal + winget-pkgs + LiberNT CLI',
            'peloader      0.1.0   x86_64 Windows PE32+ & DLL loader',
          ];
          const n = Math.floor(clamp01((t - 2.1) / 1.1) * pkgs.length);
          ctx.font = '11px ui-monospace, monospace'; ctx.fillStyle = '#d1edfc';
          for (let i = 0; i < n; i++) ctx.fillText('  ✓ ' + pkgs[i], wx + 18, wy + 298 + i * 18);
        }
        drawBadge(4, 'Neofetch Logo & seal');
      } else if (scene === 4) {
        drawDesktopChrome(tGlobal, -1, 3, 0);
        drawWindow(28, 44, 444, 412, 'Discover  —  Linux Software Manager (Flathub)', 'discover');
        fillRR(46, 86, 408, 30, 8, 'rgba(23, 41, 71, 0.92)');
        ctx.strokeStyle = '#5ce1e6'; ctx.lineWidth = 1.5;
        ctx.beginPath(); ctx.arc(62, 100, 4.8, 0, Math.PI * 2); ctx.stroke();
        ctx.beginPath(); ctx.moveTo(65.5, 103.5); ctx.lineTo(69.5, 107.5); ctx.stroke();
        ctx.font = '12px system-ui, sans-serif'; ctx.fillStyle = '#a3cce8';
        ctx.fillText('Search Flathub & Seal Linux apps...', 78, 105);

        [
          ['Mozilla Firefox', 'Fast Web Browser • Flathub', 'firefox', t > 1.3],
          ['Blender 4.x', '3D Modeling & Animation • Flathub', 'blender', t > 2.2],
          ['Visual Studio Code', 'Code Editor • Flathub', 'vscode', true],
          ['VLC Media Player', 'Universal Video Player • Flathub', 'vlc', true],
        ].forEach(([name, desc, iconKey, inst], i) => {
          const ay = 132 + i * 74;
          fillRR(46, ay, 408, 62, 10, 'rgba(20, 36, 61, 0.90)', 'rgba(92,225,230,0.24)', 1);
          drawIcon(iconKey, 56, ay + 10, 42);
          ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#f0fcff';
          ctx.fillText(name, 110, ay + 27);
          ctx.font = '11px system-ui, sans-serif'; ctx.fillStyle = '#a3cce8'; ctx.fillText(desc, 110, ay + 45);
          fillRR(356, ay + 18, 86, 26, 7, inst ? '#24b885' : '#009ed6');
          ctx.font = 'bold 11.5px system-ui, sans-serif'; ctx.fillStyle = '#fff';
          ctx.textAlign = 'center'; ctx.fillText(inst ? 'Installed ✓' : 'Install', 399, ay + 35); ctx.textAlign = 'left';
        });

        drawWindow(488, 44, 444, 412, 'seal-store  —  winget-pkgs & LiberNT', 'sealstore');
        const lines = [
          ['$ seal-store search notepad --source winget', '#5cf5cc'],
          ['Querying github.com/microsoft/winget-pkgs ...', '#add6f0'],
          ['  [winget] Notepad++.Notepad++   v8.7.x', '#f0fcff'],
          ['  [winget] 7zip.7zip             v24.09', '#f0fcff'],
          ['  [winget] VideoLAN.VLC          v3.0.21', '#f0fcff'],
          ['', ''],
          ['$ seal-store install-libernt', '#5cf5cc'],
          ['Fetching github.com/LiberNT/LiberNT (GPL-3.0)', '#00e5ff'],
          ['Extracting amd64 PE32+ Win32 DLLs...', '#dbf0ff'],
          ['  ✓ /usr/lib/peloader/sys32/shell32.dll', '#5cf5c7'],
          ['  ✓ /usr/lib/peloader/sys32/comctl32.dll', '#5cf5c7'],
          ['  ✓ /usr/lib/peloader/sys32/shlwapi.dll', '#5cf5c7'],
          ['  ✓ /usr/lib/peloader/sys32/version.dll', '#5cf5c7'],
          ['  ✓ /usr/lib/peloader/sys32/COPYING (GPL-3.0)', '#add6f0'],
          ['Ready! Run .exe natively via `peloader`.', '#00ebff'],
        ];
        const nl = Math.floor(clamp01(t / 3.0) * lines.length);
        ctx.font = '11.5px ui-monospace, monospace';
        for (let i = 0; i < nl; i++) {
          if (lines[i][0]) { ctx.fillStyle = lines[i][1]; ctx.fillText(lines[i][0], 504, 98 + i * 23); }
        }
        drawBadge(5, 'Discover & seal-store');
      } else {
        drawDesktopChrome(tGlobal, -1, 2, 1);
        drawWindow(38, 48, 520, 340, 'peloader  —  Native x86_64 Windows PE32+ Loader', 'konsole');
        const logs = [
          ['$ peloader --trace --dll-dir sys32 hello_dll.exe', '#5cf5cc'],
          ['[peloader] mapped 16384B PE32+ at 0x0000000140000000', '#c2e6fa'],
          ['[peloader] loading external DLL \'seal_helper.dll\'', '#00e5ff'],
          ['[peloader] calling DllMain (DLL_PROCESS_ATTACH) -> OK', '#5cf5c7'],
          ['[peloader] IAT resolved: kernel32, ntdll, seal_helper', '#c2e6fa'],
          ['Hello from Seal Linux PE32+ DLL (SealGreet OK)!', '#fff59e'],
          ['', ''],
          ['$ peloader tests/hello_msgbox.exe', '#5cf5cc'],
          ['[peloader] loaded X11 plugin libpeloader_gui.so', '#00e5ff'],
        ];
        ctx.font = '11.3px ui-monospace, monospace';
        logs.forEach(([txt, col], i) => { if (txt) { ctx.fillStyle = col; ctx.fillText(txt, 54, 100 + i * 24); } });

        if (t > 0.35) {
          const s = easeOut((t - 0.35) / 0.45);
          const bx = 340, by = 206 + (1 - s) * 24;
          fillRR(bx + 5, by + 7, 386, 170, 8, 'rgba(0,0,0,0.45)');
          fillRR(bx, by, 386, 170, 8, '#f0f2f7', '#00a6e0', 1.6);
          fillRR(bx, by, 386, 30, 8, '#123861');
          ctx.fillStyle = '#123861'; ctx.fillRect(bx, by + 18, 386, 12);
          drawIcon('win_app', bx + 8, by + 6, 18);
          ctx.font = 'bold 11.8px system-ui, sans-serif'; ctx.fillStyle = '#ffffff';
          ctx.fillText('hello_msgbox.exe  —  Win32 MessageBoxA (X11)', bx + 32, by + 19);
          drawIcon('sealstore', bx + 18, by + 48, 44);
          ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#1a2433';
          ctx.fillText('Running Windows x64 PE32+ natively', bx + 74, by + 64);
          ctx.font = '12px system-ui, sans-serif'; ctx.fillStyle = '#2e3d52';
          ctx.fillText('on Seal Linux via peloader + LiberNT!', bx + 74, by + 86);
          fillRR(bx + 149, by + 120, 88, 30, 6, '#008fcc');
          ctx.font = 'bold 13px system-ui, sans-serif'; ctx.fillStyle = '#ffffff';
          ctx.textAlign = 'center'; ctx.fillText('OK', bx + 193, by + 139); ctx.textAlign = 'left';
        }

        if (t > 2.3) {
          const oa = easeIO((t - 2.3) / 0.55);
          ctx.save(); ctx.globalAlpha = oa;
          ctx.fillStyle = '#070f1e'; ctx.fillRect(0, 0, W, H);
          drawSealLogoSquare(W / 2 - 74, 86, 148, 24, 0.8 * oa);
          ctx.textAlign = 'center';
          ctx.font = 'bold 34px system-ui, sans-serif'; ctx.fillStyle = '#f2fdff';
          ctx.fillText('SEAL LINUX 1.0', W / 2, 286);
          ctx.font = '14.5px system-ui, sans-serif'; ctx.fillStyle = '#5ce6f5';
          ctx.fillText('LFS  •  7 Zero-Dep Rust Crates  •  Papirus-Dark  •  KDE Plasma Arctic Rice', W / 2, 320);
          ctx.font = '12.5px ui-monospace, monospace'; ctx.fillStyle = '#b8dbf5';
          ctx.fillText('~950 MB–1.35 GB Live ISO  •  Dual-Boot Safe  •  github.com/fguy06790-code/RUST-LFS', W / 2, 348);
          ctx.textAlign = 'left';
          ctx.restore();
        }
        drawBadge(6, 'Native Win32 .exe');
      }

      if (t < 0.22 && scene > 0) {
        ctx.fillStyle = `rgba(7, 15, 30, ${1 - t / 0.22})`; ctx.fillRect(0, 0, W, H);
      } else if (t > 3.78 && scene < 5) {
        ctx.fillStyle = `rgba(7, 15, 30, ${(t - 3.78) / 0.22})`; ctx.fillRect(0, 0, W, H);
      }
      ctx.fillStyle = 'rgba(0, 229, 255, 0.78)';
      ctx.fillRect(0, H - 2.5, W * (tGlobal / DURATION), 2.5);
    }

    function syncUI() {
      const sec = Math.floor(playTime);
      timeLabel.textContent = `00:${String(sec).padStart(2, '0')} / 00:24`;
      scrubber.value = Math.round(playTime * 100);
      const curScene = Math.min(5, Math.floor(playTime / 4.0));
      chapBtns.forEach((b, i) => {
        if (i === curScene) {
          b.style.borderColor = 'var(--primary)';
          b.style.color = 'var(--foreground)';
          b.style.fontWeight = '600';
        } else {
          b.style.borderColor = 'var(--card-border)';
          b.style.color = 'var(--muted-foreground)';
          b.style.fontWeight = '400';
        }
      });
    }

    function tick(now) {
      const dt = Math.min(0.05, (now - lastTs) / 1000);
      lastTs = now;
      if (playing) {
        playTime += dt * speed;
        if (playTime >= DURATION) playTime = recording ? DURATION : 0;
      }
      renderFrame(playTime);
      syncUI();
      requestAnimationFrame(tick);
    }

    btnPlay.addEventListener('click', () => { playing = !playing; btnPlay.textContent = playing ? 'Pause' : 'Play'; });
    btnRestart.addEventListener('click', () => { playTime = 0; playing = true; btnPlay.textContent = 'Pause'; });
    btnSpeed.addEventListener('click', () => {
      speed = speed === 1.0 ? 1.5 : (speed === 1.5 ? 0.75 : 1.0);
      btnSpeed.textContent = speed.toFixed(2).replace(/0$/, '') + 'x';
    });
    scrubber.addEventListener('input', () => { playTime = Number(scrubber.value) / 100; renderFrame(playTime); syncUI(); });
    chapBtns.forEach(btn => btn.addEventListener('click', () => {
      playTime = Number(btn.dataset.scene) * 4.0 + 0.25;
      renderFrame(playTime); syncUI();
    }));

    btnExport.addEventListener('click', () => {
      if (recording) return;
      if (typeof MediaRecorder === 'undefined' || !canvas.captureStream) {
        btnExport.textContent = 'Use .avi file';
        return;
      }
      recording = true; speed = 1.0; btnSpeed.textContent = '1.0x';
      playTime = 0; playing = true; btnPlay.textContent = 'Pause';
      btnExport.textContent = 'Recording 24s…'; btnExport.disabled = true;
      const stream = canvas.captureStream(30);
      const mime = MediaRecorder.isTypeSupported('video/webm;codecs=vp9') ? 'video/webm;codecs=vp9' : 'video/webm';
      const rec = new MediaRecorder(stream, { mimeType: mime, videoBitsPerSecond: 3_500_000 });
      const chunks = [];
      rec.ondataavailable = e => { if (e.data && e.data.size > 0) chunks.push(e.data); };
      rec.onstop = () => {
        const blob = new Blob(chunks, { type: 'video/webm' });
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url; a.download = 'seal-linux-showcase.webm'; a.click();
        setTimeout(() => URL.revokeObjectURL(url), 5000);
        recording = false; btnExport.disabled = false; btnExport.textContent = 'Export .webm';
      };
      rec.start();
      const watch = setInterval(() => {
        if (playTime >= DURATION - 0.05) { clearInterval(watch); rec.stop(); }
      }, 100);
    });

    window.addEventListener('themechange', () => renderFrame(playTime));
    requestAnimationFrame(tick);
  </script>
</body>
</html>
"""


def main():
    repo_root = Path(__file__).resolve().parent.parent
    assets = {
        "logo": jpeg_data_uri(repo_root / "branding" / "seal-logo.jpg", 200, 200, 1, 82),
        "wallpaper": jpeg_data_uri(repo_root / "branding" / "seal-wallpaper.jpg", 640, 360, 0, 76),
    }
    icon_dir = repo_root / "showcase" / "papirus-icons"
    for svg in sorted(icon_dir.glob("*.svg")):
        assets[svg.stem] = svg_data_uri(svg)

    html = HTML_TEMPLATE.replace("__ASSETS_JSON__", json.dumps(assets, separators=(",", ":")))
    targets = [repo_root / "showcase" / "seal-linux-showcase.html"]
    if len(sys.argv) > 1:
        targets.append(Path(sys.argv[1]))
    for t in targets:
        t.parent.mkdir(parents=True, exist_ok=True)
        t.write_text(html, encoding="utf-8")
        print(f"Wrote {t} ({len(html) / 1024:.1f} KiB, {len(assets)} embedded real assets)")


if __name__ == "__main__":
    main()
