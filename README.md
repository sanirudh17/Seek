<p align="center">
  <img src="app/assets/seek-icon-source.png" width="112" height="112" alt="Seek icon" />
</p>

<h1 align="center">Seek</h1>

<p align="center"><strong>A fast, local file manager and search for Windows.</strong><br/>
Find a file, look inside it, tidy your folders, and get back to work.</p>

<p align="center">
  <a href="https://github.com/sanirudh17/Seek/releases/latest"><img src="https://img.shields.io/github/v/release/sanirudh17/Seek?label=download" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="GPL-3.0 license" /></a>
  <img src="https://img.shields.io/badge/platform-Windows_x64-0078d6" alt="Windows x64" />
</p>

## Overview

Seek is a native Windows file manager built around a local filename index. It browses folders in split panes and tabs, searches names and contents, previews documents, pictures and video, renames and organizes files, works on PDFs and pictures, and shows where your disk space goes. It is quick and light: a folder of 100,000 files opens in about 0.3 seconds, using about 80 MB of memory. Everything runs on your PC under your ordinary Windows account: there is no sign-in, cloud service, telemetry, tray icon or background updater. An optional helper service speeds up indexing on NTFS drives and is only installed when you ask for it.

Release notes for each version are on the [Releases](https://github.com/sanirudh17/Seek/releases) page.

## Contents

- [Download and install](#download-and-install)
- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Settings and saved data](#settings-and-saved-data)
- [Optional helper](#optional-helper)
- [Update and uninstall](#update-and-uninstall)
- [Building from source](#building-from-source)
- [Project structure](#project-structure)
- [License and credits](#license-and-credits)

## Download and install

Download the **Setup EXE** from the [latest release](https://github.com/sanirudh17/Seek/releases/latest). Seek needs x64 Windows and is tested on Windows 11.

1. Run the installer normally, without **Run as administrator**.
2. Accept the license. If Seek is already installed, close it and approve replacing its program files; your saved data is kept.
3. Choose whether to add a desktop shortcut. A Start menu shortcut is always created.
4. Open **Seek** from Start.

Seek installs in `%LOCALAPPDATA%\Programs\Seek` for your account only and appears in **Settings > Apps > Installed apps** with its own uninstaller. The installer never installs the helper service. The package is not code-signed, so Windows may show a reputation warning.

Each release also has a portable ZIP (used by the in-app updater) and a `SHA256SUMS.txt` file. To check a download:

```powershell
Get-FileHash .\Seek-<version>-Setup-x64.exe -Algorithm SHA256
```

## Features

### Browse

- **Split panes and tabs.** Split right or down, drag dividers, zoom one pane, and move or copy files between panes. Each pane has its own tabs, and clicking a pane focuses it. Tabs sit in a row above the files or in the sidebar (new ones at the top or the bottom of the list), slide smoothly as you switch and reorder them, and can carry a row of related folders. Right-click a tab to pin it, put it in a named group that folds away, duplicate it or close the others; point at one to see what is in it.
- **Five views.** List (with inline folder expansion), Icons (size, spacing and label position are adjustable), Gallery (with an optional large preview), Columns and Photos. Each folder remembers its own view and sort.
- **Photos.** A folder's pictures and videos as tiles, grouped by month, with a timeline beside the grid: point at it to see a month and its counts, click or drag to go there, and filter by year or month.
- **Compare and browse together.** With two folders side by side, items are tagged "Only here", "Newer" or "Different size". Link the panes and opening a subfolder or going up in one does the same in the other.
- **Shelf.** Drop files, tabs or sidebar places on the shelf as you move around, then move or copy them all into the folder you end up in.
- **Swipe to go back.** Swipe with two fingers on a touchpad to go back or forward, as in a browser.
- **Live folders.** A folder on screen updates the moment something changes on disk: a finished download, a file saved by another app, or a change made by a coding agent. New items appear at the top.
- **Sidebar.** Your Windows folders (including OneDrive-redirected ones), This PC with its drives, the computers and drives on your network (found by themselves), WSL, saved searches and your own groups, with icons in your accent colour. Drag folders onto it to pin them, or drop files on a folder there to move them in. Right-click a place to open it in a new tab or pane, copy its path or remove it.
- **This PC.** Every drive with its name and free space. USB drives and discs appear when plugged in and leave when removed; phones and cameras are listed and open in File Explorer.
- **Addresses.** Press `Ctrl+L` to focus and pre-fill the current folder path, see every folder and file the path could go on to in a scrolling list (in the slashes you type) or press `Tab` to complete it, or type `%TEMP%`, `~` or `cd <folder>` and press Enter (entering a file path reveals it in its parent folder).
- **Folder sizes** in the list, straight from the index.
- **Git status.** Inside a repository, changed, new and conflicting files are coloured as in a code editor, and the status bar shows the branch and how many changes there are.
- **Information panel.** The picture or a preview, the name and a short list of facts, with dates, size on disk and ownership under More, in a resizable panel. It shows a picture's main colours (click one to copy it), and its actions sit in one tray at the foot, for one file or several.
- **Reopen as you left it.** Panes, tabs and folders come back when you start Seek. `Ctrl+Shift+T` reopens a tab you closed. Closing Seek closes it: nothing stays in the background.

### Search

- **Filename search** over the local index, with type and extension filters (`photo ext:jpg`, `report ext:pdf`), wildcards (`*.pdf`, `report-??.docx`, `*.pdf|*.docx`), multi-word ranking that prioritizes names containing every search word together, tolerance for a typo inside a name (`reprot` finds MyReport.docx), and suggestions as you type.
- **Content search** inside text, code, Markdown, Word documents, PDFs and screenshots (read by Windows on your PC) in the folders you choose. Results stream in while the scan runs, and skipped or unreadable files are listed.
- **Largest files and folders** anywhere in the index.
- **Saved and recent searches**, shown in the sidebar and in Jump.

### Look inside files

- **Quick Look** (Space) for pictures, videos, PDFs, Word documents and Excel sheets: zoom, pan, actual size, GPU-accelerated inline picture editing (8-handle crop, rotate, flip, pen, highlighter, arrow, shapes, text and permanent pixel-level redaction), smooth inline video playback and editing (scrubbing filmstrip, trim, crop, rotate, mute and save frame), and keyboard navigation across pages and files.
- **Code, text and config previews** with palette-matched syntax highlighting for 25 languages, selectable read-only text with copy support, formatted and raw views for JSON and XML packed onto one line, optional line wrapping, and automatic `.env` secret masking with click-to-reveal.
- **Previews** in the information panel and Gallery, loaded only for what you select, with instant multi-select summaries.
- **Document panes** open text, code, Markdown, pictures and videos beside your files for reading or editing, with find, optional auto-save, optional backups and atomic saves.
- **CSV files as tables** and a ZIP's contents, without opening either.
- **Image tools and PDF tools** from the information panel or the "N selected" menu: convert and resize pictures; join, split and turn PDFs into new files.
- **Ask about files** with a coding agent on your PC, such as Claude Code, Codex, Gemini CLI, Copilot, OpenCode or any other that speaks the Agent Client Protocol: works on any file. Documents are answered from their text, pictures and videos from what they show, and programs from their maker and signature, with a web search for their project page. Nothing is sent until you ask.

### Work with files

- **Everyday actions:** open, open with, reveal, copy, cut, paste, rename, new folder, Recycle Bin, permanent delete and properties, from menus, the keyboard or drag and drop. Programs and installers open at once, through Explorer as its own double-click does, and a folder's programs are checked by Windows while you look at them, so a new download doesn't wait on its first malware scan when you open it.
- **Drop from anywhere.** Files from Explorer, pictures and links from a browser, and attachments and emails from Outlook land in the folder the moment they're dropped.
- **What's using this?** Lists the programs holding a file open, with End and End all, when a delete, move or rename is blocked.
- **Open in Terminal** in the folder on screen (Ctrl+Alt+T).
- **Right-click menus laid out like Windows 11's,** with icons, shortcuts and View, Sort by and New submenus. **Show more options** opens the full Windows menu instantly, in Seek's theme, or on every right-click if you prefer.
- **Safe moves.** Drives, your user folder and Windows' own folders (Documents, Desktop, Downloads and the rest, OneDrive included) are never moved by accident; they can still be copied.
- **Pause, resume or stop** a long copy or move from a small card that shows its speed.
- **Archives.** Extract ZIP, 7z and tar archives.
- **Undo and redo** for file operations, including batch renames, with an operation history that can recover from interrupted work.
- **Multi-select** with Ctrl and Shift; consecutive selected rows show as one block.

### Rename and organize

- **Batch rename** with live preview: replace text, number names, or build a list of steps with variables and presets, ready-made or your own. Clean up takes off leftovers such as (1), copy and final_v3 and writes dates one way; names can change case (Title Case, kebab-case, snake_case and more) and use when, where and with what a photo was taken, or a song's track, artist, title and album. Conflicts are shown before anything changes.
- **Suggest names** reads names from what files say about themselves: a document's title or first heading, a slide deck's first title, an invoice's number and date, music tags, or a photo's date taken. The rules are fixed, so the same file always gets the same suggestion. Only names that say nothing (scan0001, untitled, Document1, IMG_1234, random IDs) are replaced automatically; a name you chose is only ever offered an alternative. An agent on your PC can suggest names from the contents instead, in the same list.
- **Organize a folder** by type, by date taken (Year and Month folders) or by name (camera sequences and versions of one document), or describe the groups in your own words and let your coding agent propose them from the file names. You review the groups first, and one Undo puts everything back.

### Storage

- **Overview** of any drive or folder, picked from a list of all your drives: space used and free, one band with a colour of its own for each kind of file, the largest folders with drill-down and the largest files, pre-warmed once the index is ready so Storage opens without waiting.
- **Cleanup suggestions** for caches apps rebuild on their own (developer tools, browsers, editors, chat apps, graphics drivers), old temporary files, crash dumps, app logs, unfinished downloads, old installers and build folders in long-untouched projects. Sign-in tokens, locally installed packages and tracked source folders are never offered. Tick the groups you want and clean them in one go, with live progress and a Stop button. The list counts only space you really get back: what an open app is using is shown with the app's name and left out, and a file shared between folders counts once. You see the free space before, after, and as it is once done. Caches, temporary files and build folders are deleted in place, since they rebuild on their own; downloaded AI models, unfinished downloads and old installers go to the Recycle Bin and can be undone.
- **Find duplicates** confirms identical files by their full contents and checks each file again just before moving it. Hard links, cloud placeholders and system files are left out, and identical folders are found too.
- **Similar images** finds resized, recompressed or lightly edited copies of a picture at three levels, in one folder or everywhere. Pictures are compared upright and by colour, and shown side by side; nothing is selected for you, and one picture of every group always stays.

### Jump and commands

- **Jump** (Ctrl+K) goes to any folder, recent file, saved search, setting, view or command, including Storage, Find duplicates and Find similar images.
- **Saved commands** run a program of your choice on the selection, with explicit arguments. Saving a command never runs it.
- **Worktrees** lists Git repositories and their worktrees with branch, status and rebuildable size, with quick open and permanent removal behind an explicit confirmation.

### Coding agents

Seek is an MCP server (`seek.exe --mcp`), so coding agents such as Claude Code, Codex and others can search, read and tidy files through it. Agents can only change files inside the folders you allow in **Settings > Agents**, changes go through the same undo history as your own, and organizing needs a reviewed plan first. The page shows which agents are connected and what they did. See [docs/MCP.md](docs/MCP.md).

### Windows integration

- **Default file manager** (optional): folders and drives you open from anywhere, and Win+E, open in Seek, and "Show in folder" in other apps opens Seek with the file selected. Seek doesn't need to be running. Turning it off gives everything back to File Explorer.
- **Open and Save dialogs** (part of Default file manager): other apps' Open and Save dialogs open in a Seek tab, with the file types, name and overwrite question the app asked for, Edge and its web apps included. A file still downloading is handed over once it has finished. In any standard dialog, press Ctrl+G to jump it to the folder open in Seek.
- **Explorer menu:** "Open in Seek" on folders and drives, and "Show in Seek" on files.
- **Open with:** Seek is listed when Windows asks which app to use.

### Appearance

- **A frosted window.** The sidebar, tabs and toolbar sit on frosted glass in the theme's own colour, and your files float on it as one rounded card, in light and dark. Menus, dialogs, Quick Look and the editors share the same glass.
- **Sixteen themes** in four families, each light, dark or following Windows, with folders, icons and Storage's colours to match.
- **Your choice of glass.** One Glass effect slider goes from clear and bright to calm and nearly solid, with styles, blur, grain and a picture background beside it. Solid turns the glass off.
- **Layout.** The layout editor reorders and hides toolbar buttons and sidebar sections.

## Keyboard shortcuts

Shortcuts work inside Seek's window, not system-wide. Press **F1** in Seek for the full list.

| Keys | Action |
| --- | --- |
| Ctrl+L | Search or go to a folder |
| Ctrl+K | Jump |
| Ctrl+T / Ctrl+W | New tab / close tab |
| Ctrl+Shift+T | Reopen closed tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+Enter | Open folder in a new tab |
| Alt+0 / Alt+1-9 | All locations / sidebar items |
| Ctrl+1 / 2 / 3 / 4 / 5 | List / Icons / Gallery / Columns / Photos |
| Ctrl+J | Icon view options |
| Ctrl+B | Toggle sidebar |
| Ctrl+I | Toggle information panel |
| Ctrl+, | Settings |
| Ctrl+\ / Ctrl+Shift+\ | Split right / down |
| Ctrl+Shift+W | Close pane |
| F6 / Shift+F6 | Next / previous pane |
| Ctrl+Shift+Enter | Zoom pane |
| Alt+F5 / Alt+F6 | Copy / move to the other pane |
| Ctrl+A | Select all |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Ctrl+Shift+O | Show in folder |
| Ctrl+Shift+C | Copy path |
| Ctrl+Shift+N | New folder |
| F2 | Rename |
| Alt+Enter | Properties |
| Delete / Shift+Delete | Recycle / delete permanently |
| Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z | Undo / redo |
| Ctrl+H | Show or hide hidden files |
| Alt+Left / Alt+Right / Alt+Up | Back / forward / parent folder |
| Ctrl+Alt+T | Open in Terminal |
| Space | Quick Look |
| Up / Down (Quick Look) | Previous / next file |
| Left / Right (Quick Look) | Previous / next page |
| Ctrl++ / Ctrl+- / Ctrl+0 / Ctrl+1 | Zoom in / out / fit / actual size |
| Ctrl+F / Ctrl+S | Find / save in a document pane |
| Ctrl+G (in another app's Open or Save dialog) | Jump the dialog to Seek's folder |
| F1 | Keyboard shortcuts |

## Settings and saved data

Settings are grouped into Appearance, Glass and background, Files and search, Text editing, Previews, Keyboard shortcuts, Saved commands, Locations, Helper, Agents and Updates. Among them: the default view, tab layout, Seek as the default file manager, search ranking, indexed and excluded locations, content search locations, auto-save and backups, preview options and update checks.

Saved data lives in `%LOCALAPPDATA%\Seek`: the filename index, settings, window and pane layout, opened-item records and, if enabled, saved document text for faster content search. Saved document text is compressed, encrypted for your Windows account and capped in size. Nothing in your profile is part of a download, and each Windows account has its own data.

## Optional helper

Seek works without the helper, using ordinary folder listings and change tracking. **Settings > Helper > Install helper** asks for administrator approval to install a service that reads NTFS metadata and its change journal for faster indexing; the app itself always runs unelevated, and the helper can't read files your account can't. Remove it with **Settings > Helper > Uninstall helper** before uninstalling Seek.

If Seek is already removed, this removes the helper for your account (it asks for administrator approval):

```powershell
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$helper = Join-Path $env:ProgramFiles ("Seek Helper\{0}\seek-helper.exe" -f $sid)
Start-Process -FilePath $helper -Verb RunAs -ArgumentList @('uninstall', '--sid', $sid) -Wait
```

## Update and uninstall

**Settings > Updates** checks GitHub for a newer release once when Seek starts (on by default) or when you press **Check now**. No file names, searches or paths are sent. **Download and restart** downloads the release over HTTPS, checks its SHA-256 checksum and contents, replaces the program files and restarts Seek; your saved data and the helper are untouched, and a failed update restores the previous files. You can also install a newer Setup EXE over the current one.

Uninstall from **Windows Settings > Apps > Installed apps > Seek**, or run `Uninstall.exe` in `%LOCALAPPDATA%\Programs\Seek`. A separate prompt (default No) asks whether to delete your saved data. The uninstaller also removes Seek's Explorer menu entries and gives folders back to File Explorer.

## Building from source

Requirements: Rust **1.100.0 x86_64-pc-windows-msvc**, Visual Studio 2022 Build Tools with **Desktop development with C++**, Windows SDK **10.0.26100.0** (for `rc.exe` and `fxc.exe`), and [NSIS 3](https://nsis.sourceforge.io/) to build the Setup EXE. The toolchain and framework revisions are pinned.

```powershell
git clone https://github.com/sanirudh17/Seek.git
cd Seek

rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --component rustfmt --component clippy

cargo build --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

# Optimized app, helper, portable ZIP, Setup EXE and SHA256SUMS.
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-release.ps1
```

The package appears under `target/release-package/`. Building never signs, installs the helper or uploads anything.

For development, run Seek with its own disposable index and profile so your saved data is never touched:

```powershell
cargo run -p seek -- --walker --root "$env:TEMP" --data .bench-data/development-profile
```

A copy run with `--data` never changes Explorer's menu entries or default-app settings.

## Project structure

```text
app/                          Native GPUI app, Windows resources and icon
crates/engine/                Filename index, search and Windows file system drivers
crates/seek-helper/           Optional indexing service and its install commands
crates/seek-cli/              Developer verifier and benchmark tools
vendor/gpui-component/        GPUI Kit 1.0 source with documented local patches
vendor/gpui-platform-windows/ GPUI 0.3 Windows backend with documented local patches
vendor/gpui-renderer-d3d11/   GPUI 0.3 Direct3D 11 renderer with documented local patches
packaging/                    Installer, uninstaller and supplemental notices
scripts/                      Build, packaging and validation tools
docs/                         Design notes, measurements and reference documents
THIRD-PARTY-NOTICES.txt       Full redistribution notices and license texts
```

## License and credits

Copyright (C) 2026 Seek contributors. Seek is free software: you can redistribute it and modify it under the terms of the [GNU General Public License, version 3](LICENSE) (GPL-3.0-only). Anything you distribute that is built on Seek's code must be released under the same license, with its complete source. Seek comes with no warranty; see the license for details.

**Name and logo:** the name "Seek" and the Seek logo and icons are not covered by the license. A modified or redistributed version must use a different name and icon, and must not suggest it is Seek or endorsed by its authors.

Releases include [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) with the complete license texts of shipped components. Seek's Open and Save dialog is adapted from [rustyfiles](https://github.com/gelenmedya/rustyfiles) (MIT). The interface uses [GPUI](https://github.com/zed-industries/gpui) and [GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), Hugeicons and Lucide artwork, and the Figtree and Geist fonts (SIL OFL). Each dependency's license governs its component.
