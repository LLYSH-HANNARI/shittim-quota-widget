<p align="center">
  <img src="assets/logo.png" width="84" alt="Shittim Quota Widget" />
</p>

<h1 align="center">Shittim Quota Widget</h1>

<p align="center">
  A lightweight Windows desktop widget built with Rust and Tauri v2, letting Arona and Plana keep an eye on your AI model quotas.
</p>

<p align="center">
  <a href="README.md">简体中文</a> | <a href="README.ja.md">日本語</a> | <strong>English</strong>
</p>

---

If you code with **Antigravity**, **Codex**, or **DeepSeek Harness**, it is easy to hit a quota wall mid-task or get tired of switching windows just to check usage. This small widget is built to solve that without getting in your way.

Built with Rust, Tauri v2, and Windows' native WebView2, it keeps a small footprint with low background overhead and frame-rate pacing for high-refresh-rate monitors. Leave it tucked in a corner to glance at remaining quotas, pat the character's head, or read a quick line of dialogue without slowing down your PC or worrying about official tool updates overwriting a plugin.

> [!TIP]
> **Companion Theme Plugin**: Pair this widget with [Shittim Chest Themes (`shittim-chest-themes`)](https://github.com/LLYSH-HANNARI/shittim-chest-themes) for a cohesive *Blue Archive*-inspired look with automatic day/night theme syncing between Arona and Plana.

## What It Does

- **Watches all three tools at once**: Automatically detects running instances of Antigravity, Codex, and DeepSeek Harness. A compact progress bar sits below the character; click it to browse a 3-page detail card showing remaining quotas, daily/weekly/monthly token usage, and live status for each tool.
- **Auto-switches between Arona and Plana**: Follows the light or dark theme of your active coding tool by default, switching automatically between Arona and Plana. You can also lock one character or follow a specific tool or the Windows theme in Settings.
- **Spine animations and reactions**: Includes built-in Spine models for Arona and Plana whose gaze subtly follows your cursor, reacting with expressions and speech bubbles when tasks finish, quotas run low, or you pat their heads.
- **Full trilingual UI with independent voice settings**: The detail card, Settings panel, tray menu, and right-click menu all support English, Japanese, and Simplified Chinese. Interface language follows your system by default and switches live without restarting. Dialogue language and voice audio are configured separately; voice is muted by default and can be switched to Japanese or Chinese whenever you want.
- **Window docking and low-footprint auto-start**: Docks along the edge of your active coding window and moves with it, or stays pinned anywhere on the desktop. Enable **Launch With AI Tools** in Settings and only a ~3 MB background watcher stays idle until you open a selected tool, then the widget appears automatically and exits once all selected tools close.
- **Built-in self-updates**: When a new version is available, the tray and Settings panel notify you. A single restart applies the update in place without manually downloading archives every time.

## Installation

Supports **Windows 10 / Windows 11 64-bit** only. Windows 11 already includes the WebView2 runtime, and the installer guides Windows 10 users through installing it if needed. The setup wizard also matches your system language across English, Japanese, and Simplified Chinese automatically.

Open the [Releases page](https://github.com/LLYSH-HANNARI/shittim-quota-widget/releases) and download whichever package fits your setup:

### Option 1: Installer

Best for most users.

1. Download `Shittim-Quota-Widget-Setup-win-x64.exe`.
2. Double-click it and click through the setup wizard to finish installing.
3. Launch from the Start Menu or desktop icon.

### Option 2: Portable

Choose this if you prefer unzipping and running without an installer.

1. Download `Shittim-Quota-Widget-Portable-win-x64.zip`.
2. Extract the full archive to any regular folder outside protected system directories.
3. Double-click `Shittim-Quota-Widget.exe` to start.

Both packages share the exact same features and support in-place automatic updates.

## Quick Start

### 1. Open and check usage right away

Once launched, Arona or Plana appears at the edge of your screen with no extra setup needed:

- **Codex**: Automatically reads local rate limits and token logs.
- **DeepSeek Harness**: Counts local token consumption automatically. If you prefer tracking a daily cap, set a daily token budget in Settings and the bar switches to remaining percentages.
- **Antigravity**: Counts local token usage by default. To see official remaining percentages as well, follow Step 2 below.

### 2. Enable Antigravity live quota sync

Antigravity's official remaining percentages are read through its own local sync port. The widget includes a one-click helper for this:

1. Double-click the tray icon in the bottom-right corner of the taskbar to open **Settings**.
2. Scroll down to the **Quota Sync & Budgets** section.
3. Click **Patch Shortcuts**, or click **Create Desktop Icon** to generate a standalone launcher.
4. Fully quit Antigravity, then reopen it from the configured shortcut or click **Launch in Sync Mode** inside the panel.

This only appends a localhost-only launch argument to the shortcut and never touches any file inside Antigravity's install directory. If you no longer want it, click **Restore** right beside it to revert the shortcut.

### 3. Auto-launch and auto-exit with your tools

If you do not want to open and close the widget manually each time, open the **Auto Start** section in Settings:

1. Turn on **Launch With AI Tools**.
2. Check the tools you use.
3. Keep **Auto-Exit When All Closed** enabled.

Your desktop stays clean when you are not coding, and the widget only appears while those tools are running.

## Controls & Shortcuts

| Action or Shortcut | What It Does |
| --- | --- |
| Left-drag character | Move the widget freely |
| Click bottom compact bar | Expand or collapse the 3-page detail card |
| Right-click character | Open quick menu for character, theme, voice, docking, or hiding |
| Double-click tray icon | Open the Settings panel |
| Right-click tray icon | Show widget, refresh data, check updates, or quit |
| `Ctrl + Alt + S` | Bring the widget back into view if hidden, covered, or off-screen |
| `Ctrl + Alt + Shift + S` | Turn off **Click-Through Mode** when clicks pass through the widget |

## Privacy & Security

Built for local display from day one, without touching sensitive data:

- **No credentials touched**: Never reads, parses, or saves passwords, cookies, OAuth tokens, or Codex and DeepSeek login files.
- **No chat content stored**: Scans local logs only for numeric token counts, remaining percentages, and step status; conversation text is never recorded, shown, or uploaded.
- **No host app modifications**: Runs as an independent process and never injects into or edits files inside Antigravity, Codex, or DeepSeek Harness install directories.
- **No unrelated network requests**: All quota syncing happens strictly on localhost. Aside from checking for app updates, no outbound requests are sent.

## Building from Source

If you want to tweak the code or build locally, make sure **Node.js 22+** and the **Rust stable toolchain** are installed.

```powershell
# 1. Start local development build
npm run dev:tauri

# 2. Run tests and trilingual checks
npm test

# 3. Build the portable package into dist-tauri
npm run build:tauri:portable

# 4. Build NSIS installer and portable package; install Tauri CLI on first run
cargo install tauri-cli --version "^2" --locked
npm run build:tauri:nsis
```

## Disclaimer

> [!IMPORTANT]
> - **Design Inspiration & Tribute**: This is an unofficial, independently developed desktop utility inspired by *Blue Archive* and its original rights holders (NEXON Games / Yostar, etc.). All rights to Arona, Plana, and their character artwork, animations, and voice assets belong to their respective copyright holders. This project is also not affiliated with, endorsed by, or officially connected to Antigravity (Google), Codex (OpenAI), DeepSeek Harness (DeepSeek), or their respective companies.
> - **No Official Proprietary Source Code**: All standalone desktop logic, local status monitoring, and UI rendering integration in this project are independently designed and written by the author (using the public Spine runtime for frontend skeletal animation playback) and contain no official closed-source commercial code, protected source code, or proprietary binary assets from any of the companies mentioned above.
> - **Use at Your Own Risk**: This codebase is provided solely for software engineering exchange, interaction design exploration, and personal study. Users installing or running this application should independently evaluate any potential impact on their local software environment; the author provides no warranty and assumes no liability for any software issues or consequences arising from its use.
