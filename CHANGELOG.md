# Changelog

## 1.4.1

#### Changed

- **The app icon** is the folded S on a plain black tile, without the glass shine. It is compact and centred with even space around it, and drawn for every size Windows asks for, so it stays sharp in the taskbar, its previews and Start at any display scaling.

#### Fixed

- **Cleanup counts only the space you get back.** A file can have several names on the drive (Cargo's build folders and shared package folders are full of them), and each name was counted, so a cleanup could promise and report twice what the drive gained. The sizes in the list, the free space before and after, and the total at the end now count each file once, and files that another folder still uses count as nothing. Sizes are the space files take on the drive, so thousands of tiny files are no longer undercounted.
- **Cleanup no longer promises what it can't clear.** Folders an open app is using, such as a running browser's cache, are listed as in use with the app's name and left out of the total. After a cleanup, whatever stayed is still in the list with the reason, instead of "Nothing to clear", and the result says how much is free now.
- **Storage shows a cleanup straight away.** Cleared folders and an emptied Recycle Bin no longer stay in its list until Seek catches up with the drive.
- **Seek goes Live, and sooner.** It could stay on Scan for as long as it was open when it started while another Seek was still closing, as after an update; it now waits its turn for the Seek helper. When more changed on the drive than Windows remembers, it reads the drive's file table instead of walking every folder. Meanwhile the label under the sidebar says Catching up.
- **The Recycle Bin's size** is measured from what is in it, instead of the sizes Windows noted when the files were deleted.
- The taskbar and Start show Seek's new icon after an update, instead of keeping the old one.
- The small icon in the taskbar's window preview is no longer jagged.

## 1.4.0

Seek has a new look and a new icon: a frosted window with your files floating on it, sixteen themes, and one set of controls everywhere. It also gains a This PC page, your network and Linux folders, PDF tools, pinned tabs and tab groups, pause and resume for copies, a much stronger batch rename, and questions about any file answered by the coding agent you already use.

#### New

- **Better batch rename.** Clean up takes off leftovers such as (1), copy and final_v3 and writes dates one way. Names can change case (Title Case, kebab-case, snake_case and more) and use when, where and with what a photo was taken, or a song's track, artist, title and album. Presets has ready-made ones. Places are looked up on this PC.
- **A frosted window.** The sidebar, tabs and toolbar sit straight on frosted glass in the theme's own colour, and what you read floats on it as one rounded card. Light themes are frosted too. Quick Look, Settings, Storage and Worktrees match.
- **Glass effect** in Settings > Glass and background sets how visible the glass is, from clear and bright down to calm and nearly solid.
- **This PC** is a page of its own: every drive with its name and free space, USB drives and discs as soon as they are plugged in, network drives, and phones and cameras (these open in File Explorer). Click This PC in the sidebar, or press Alt+Up on a drive. Drives in the sidebar carry their Windows names, such as Windows (C:).
- **This PC, Network and WSL** in the sidebar. Network fills itself: this PC, the computers around it, your network drives and network locations, with nothing to type in. WSL lists your Linux distributions and shows only when there are some.
- The right-click menu starts with Cut, Copy, Rename and Delete side by side.
- The info panel shows a picture's main colours; click one to copy it. The footer shows the free space on the drive you are in.
- Quick Look, the text and Markdown editor, and the picture and video editors have the same glass controls as the toolbar.
- Line numbers sit in a slim strip of glass along the edge of the code, in every preview and editor.
- Selected files wear a muted pane of clear glass instead of a strong fill of the accent.
- The open tab, toolbar and search bar have a clearer outline in light themes.
- Folders have a new icon in the theme's own colour, in every view.
- Menus and drop-downs are the same glass as the toolbar, tabs and search bar.
- Right-click the empty part of the tab row for New tab, Reopen closed tab (also Ctrl+Shift+T), Close other tabs and Move tabs to the sidebar.
- As the default file manager, Seek opens with the file selected when another app shows a file in its folder, even when Seek isn't running. Nothing stays in the background for it.
- **Info panel**, redesigned: the picture, the name, a short list of facts, and the rest under More. Its actions sit in one tray at the foot, for one file or several.
- **Actions for several files** are in the info panel, or in the footer's "N selected" menu when the panel is closed. PDF and image tools show only when every selected file fits. Escape clears the selection.
- **Pinned tabs and tab groups.** Right-click a tab to pin it or put it in a named, coloured group that folds away. Dropping a tab between two of a group adds it. Pinned tabs stay when you close the others, and everything comes back with the session. Pointing at a tab shows the newest files in it.
- **Pause and resume** a copy or move, in Seek's own small progress card with speed and Stop, in place of Windows' progress window.
- **PDF tools**: join PDFs in the order you choose, split one by pages or ranges, turn pages. The results are new files.
- **Previews** for CSV and TSV files as a table, and for what a ZIP holds.
- **Find the words in screenshots.** Content search reads screenshots with Windows' own text recognition, on this PC.
- **Ask about files.** With Claude Code, Codex or any other agent that speaks the Agent Client Protocol installed and signed in (Antigravity, OpenCode, Gemini CLI, Copilot, Cursor and about 25 more; choose one from the list), ask a question about any file: documents by their text, pictures and videos by what they show, programs by their maker and signature, with their project page looked up on the web. Get names from what files hold, photos and videos included (Suggest names), or describe how a folder should be grouped (Organize, "Describe it"). Nothing is sent until you press the button, each place says what is sent, and names and groups are reviewed before anything changes.
- **Storage lists the largest files**, beside the largest folders, each with a way to its folder and to the Recycle Bin.

#### Changed

- **A new app icon.** Seek's folded S with its search handle is redrawn on dark glass, with a simpler drawing for small sizes so it stays sharp in the taskbar.
- Storage shows the drive as one band, a colour of its own for each kind of file in every palette, easy to tell apart with colour blindness too; pointing at a kind picks it out, and what the ticked cleanup would free is hatched before anything is touched.
- Cleanup is two short lists: what comes back when needed, and your own files, which go to the Recycle Bin. Only the first starts ticked; a bar shows the drive's free space now and after. Duplicates show short locations and real file icons.
- The shelf is a tray over the files instead of a card in the sidebar, and its drop zone appears only while files are dragged. Drives in the sidebar show how full they are.
- All locations is the first of the Favorites, on Alt+0. Ctrl+K opens the command palette.
- **Keep running in the background** is gone: closing Seek closes it.
- The Tint sliders and the Tinted style are gone; the glass follows the palette.
- Eight new palettes: Slate, Stone, Sage, Cocoa, Cherry, Midnight, Glacier and Olive. All sixteen are shown in four families, each drawn as the window will look.
- Every dialog, menu panel and pop-up shares one material with an even edge: no side is shinier than another.
- Tabs, buttons, sliders, switches, tick boxes, fields and progress bars share one glass finish, lit from inside and with no shadow under them: the main action is a brighter pane, the rest a quieter one, and deleting is tinted red.
- Rename, New folder, Delete permanently, What's using this? and Operation history match the newer dialogs, and Operation history says what each entry did in plain words.
- All interface icons come from the Hugeicons free set (MIT).

#### Fixed

- Formatted and Raw show only for JSON and XML packed onto a few long lines, where they differ. Files already laid out just open.
- The words in the Delete permanently buttons and in New command sit exactly in the middle.
- Shared folders (`\\server\folder`) and Linux folders open and list what they hold, and Alt+Up goes from a shared folder to its computer.
- Other apps no longer wait up to 20 seconds after "Show in folder" when Seek is the default file manager.
- Fit and 100% in Quick Look slide like the other switches.
- Rename selects the name without its extension, so typing a new name keeps the kind of file.
- Menus in Batch rename open over its window instead of behind it, and Escape closes the menu first.
- Enter runs the PDF and image tools. Compress to ZIP and Extract here are in the command palette (Ctrl+K).
- The information panel stays quick with many thousands of files selected, and Select all (Ctrl+A) shows their total size.
- The picture editor no longer opens blank until the mouse moves.
- The video editor's trim handles sit at the clip's ends as soon as it opens.
- Clicking a folder in the path at the bottom goes to it in Seek. It used to open a File Explorer window.
- The right-click View menu offers Gallery, and View and Sort by use the same names as the toolbar and the columns. Everything under More has its icon.
- The tabs in Organize stay put when you switch between them.
- Seek exits cleanly when its window closes, including after being started for another app's Open or Save dialog.
- **Open with… > Choose an app on your PC** no longer freezes Seek.
- Sorting by a column keeps its direction when the folder refreshes, and files that tie on date, size, type or folder stay in A to Z order. The toolbar menu shows the active sort, with Size: smallest first among the choices, and choosing the active column again in the right-click Sort by menu turns the order around.

#### Performance and memory

- Drives the optional helper covers are no longer watched twice, which used to set off whole-drive rescans with high CPU and memory use.
- Catching up with changes on disk is lighter: batches of changes are taken together, unchanged folders are skipped, and background indexing runs at Windows' background priority for CPU, disk and memory.
- Views are no longer rescanned every 750 ms while the index catches up, and memory used by a search is given back when Seek is idle, minimized or hidden. The helper uses less memory after a scan.

## 1.3.2

Seek is now licensed under the GNU General Public License, version 3 (GPL-3.0-only). It stays free and open source: anyone can use, study, change and share it, and anything they distribute that is built on Seek's code must be released under the same license with its complete source, so Seek can't be turned into a closed app. The name "Seek" and its logo and icons are not covered by the license, so a modified version must use its own name and icon. Version 1.3.1 and earlier were released under the MIT License, and those copies keep it. Third-party components keep their own licenses, listed in THIRD-PARTY-NOTICES.txt.

#### Changed

- The installer's license page, the LICENSE file in the program folder and the README show the GPL-3.0 terms.

## 1.3.1

A release about the details of daily use: Seek as other apps' Open and Save dialogs, dropping files in from anywhere, programs that open at once, right-click menus that fit what was clicked, and a long list of fixes.

#### New

- What's using this? (under More in the right-click menu, and in Jump) lists the programs that hold the selected files open, with End and End all. Seek never ends itself, Windows' own processes, services or Explorer. When a delete, move or rename fails because a file is in use, the message offers "See what's using it".
- Drop files from other apps: from Explorer they are copied in. Pictures and links dragged from a browser, and attachments and emails dragged from Outlook, are saved into the folder at once and selected; a link becomes a shortcut named for its site, and a name already taken gets a number, as a browser numbers a download. Files dropped on a folder in Favorites go into that folder.
- Wildcards in search, as in Explorer: *.pdf, report-??.docx, or *.pdf|*.docx for either. The search syntax list (?) shows them.
- Search forgives a typo in words inside a name too: "reprot" finds MyReport.docx and "budgte" finds (Budget).xlsx. The index is rebuilt once after updating.
- Typing a path in the search box lists every folder and file it could go on to, in a list that scrolls; choose one to fill it in, or press Tab. Typed with forward slashes (c:/users/), the suggestions use them too.
- Right-click menus made for what was clicked. A favourite or a drive: Open, Open in new tab, Open in new pane, Copy as path, Properties, Show more options, then Remove from sidebar, Hide from sidebar or New group. A tab, in the strip or the vertical list: Show or hide related folders, Duplicate tab, Close tab, Close other tabs. Every item carries its icon.
- Git status in the file list: inside a repository, file names are coloured as in a code editor (amber changed, sage new or staged, coral in conflict, a quieter amber for a folder holding changes; each palette tints them slightly), and the status bar shows the branch and how many changes there are.
- Open in Terminal (Ctrl+Alt+T, or from Jump) in the folder on screen.
- New folder in Seek's Open, Save and folder dialogs: a button in the bar (Ctrl+Shift+N), and under More in the right-click menu. In the main window it is also in the toolbar's More menu.
- After a batch rename, a toast says how many items were renamed, with Undo.
- Shortcuts: Ctrl+H shows or hides hidden files, Ctrl+Y redoes as Ctrl+Shift+Z does, Alt+Left, Alt+Right and Backspace go back and forward, and Alt+Up goes to the parent folder with the folder you left selected.
- With vertical tabs, a tab's related folders sit above its files.
- With vertical tabs, Settings > Appearance > New tabs puts new tabs at the top of the list or the bottom.
- Icon size and layout in the More menu of the Icons view.
- The mouse wheel scrolls smoothly: a notch glides over the next frames instead of jumping.

#### Open and Save dialogs

- Uploads in Edge, and in web apps installed from it such as Gemini, open in Seek. Edge adds an "Upload from mobile" button and a drop-down on Open to its dialog, and Seek used to give any dialog with controls of the app's own to Windows. Now only controls that hold a choice the app reads back (check boxes, lists, text boxes, menus) do.
- After installing with the Setup EXE, other apps' dialogs use the new version straight away, instead of the previous one until Seek was next opened.
- Upload buttons open Seek at once after the first: a Seek started for another app's dialog stays running in the background instead of quitting.
- After picking a file, the app comes straight back to the front. Before, Windows refused it, so its taskbar button flashed and its window stayed behind Seek's, where a browser slowed the page down and an upload crawled.
- Picking a file that is still downloading (a Teams or browser download a moment old) used to hand over a file the app couldn't read. Seek now waits for the download to finish, saying so in the bar, and then hands it over.
- Enter with several folders selected uploads the files inside them (up to 2,000) instead of opening the first folder. In a dialog asking for a folder, Enter chooses the selected folder, as the Select folder button does; double-click or Shift+Enter still go inside it.

#### Opening files

- Programs and installers (.exe, .msi) open at once with Enter or a double-click: Seek asks the running Explorer to open them, exactly as its own double-click does, so Windows' SmartScreen and download prompts appear straight away. Before, a downloaded program could do nothing at all, because SmartScreen's check never showed its prompt.
- A new download starts as fast as from Explorer. Windows scans a program it has not seen the first time anything opens it, and that took up to 15 seconds for a large installer when the first open was Enter's. Seek now opens the programs a folder shows in the background, without running them, as Explorer does, so the scan is done before the click. If a program still takes more than a second to appear, the status bar says Windows is checking it.
- Opening a program, installer or archive starts at once even while Seek is searching, and pressing Enter again while it starts doesn't start it twice.
- A file that no installed app opens (or whose app was uninstalled) offers Windows' "Open with" list instead of an "Application not found" box.
- Each open is written with its times to launch.log in Seek's data folder (kept under 64 KB), including when the program appeared and how much work it had done by then, so a slow one can be traced.

#### Previews

- Word documents in the preview and Quick Look show their own layout on every open: headings, lists, tables with borders, rules, bold and italic, centred and right-aligned paragraphs and blank lines, so a cover page looks like the one in Word. Before, a file just downloaded showed one block of crowded plain text.
- PDF pages draw about twice as fast: page turns in a 22 MB PDF went from about 250 ms to 125 ms.
- Formatted and Raw are offered only when formatting changes the file, at a size that suits the info panel.
- The info panel's row of file actions stays on its bottom edge, for an archive, a program or a video as much as for a document with a long preview.

#### Fixed

- Closing Seek takes the window away at once; the index and settings are saved out of sight. Before, the window stayed on screen for about five seconds.
- The list stays responsive to the arrow keys when other programs keep the computer busy.
- Right-clicking a file in a full folder such as Downloads opens that file's menu and selects it, as Explorer does. Before, it sometimes opened the folder's menu, with a square outline drawn over the row. Two blank rows under the last item leave room to right-click the folder itself.
- The folder's menu says Hide hidden files while hidden files are shown. Before, it always read Show hidden files.
- Pressing Enter in the search box selects the top result and moves to the list; Enter again opens it and Space looks inside. After clicking a search result, Space opens Quick Look instead of typing a space in the search box.
- Jump ranks what you type: "folder" or "create folder" puts New folder first, ahead of every place whose name merely contains the word. File actions also answer to the words people use for them, such as "mkdir" or "trash".
- Keyboard shortcuts work wherever the keyboard is: Ctrl+C, Ctrl+X and Ctrl+V act on the files after a click on a tab or the toolbar, and Ctrl+V pastes into an empty folder.
- Cut and paste: a moved item leaves its old folder at once, in every tab and pane showing it.
- Rows in long scrolling menus, such as the address suggestions, keep their height instead of being squeezed together.
- Typing a path no longer leaves a hint half hidden under the suggestions.
- Favorites and Locations in the sidebar open and close with the same motion as folders in the list: every row at once, settling into place.
- Vertical tabs sit as far apart as the places and tools below them.
- Tabs in a narrow split pane scroll instead of piling on top of each other.
- The right-click menus use Hugeicons like the rest of Seek, and keep to what belongs there: New folder only on empty space and in the More menu, Show in folder only for an item found somewhere else. The Open icon is a plain open folder. The last icons from another set (the Markdown toolbar, find options, the loading spinner and others) are Hugeicons too.
- Button labels sit in the middle of their buttons, and toasts such as "Cut 1 item" are centred.

## 1.3.0

#### Updated

- GPUI 0.3 and GPUI Kit 1.0 (Rust 1.100). Seek's Windows backend changes are carried over: idle windows use no CPU, windows appear only once drawn, glass, and the DirectX prewarm.

#### New

- Photos view (Ctrl+5): a folder's pictures and videos as square tiles showing whole pictures, grouped by month with a rail to jump between months. "Crop pictures in Photos" (Settings > Previews) fills the tiles instead.
- Compare panes: with two folders split side by side, items tagged "Only here", "Newer" or "Different size".
- Browse panes together (command palette): opening a subfolder or going up in one pane does the same in the other.
- Shelf: gather files from several folders in the sidebar, then move or copy them all into the open folder. Files, tabs and sidebar places can be dropped on it. While something is dragged it opens as a quiet outline to drop onto; holding items, it is one row with Move, Copy and Clear and the list beneath.
- Moves leave drives, your user folder and Windows' own folders (Documents, Desktop, Downloads, Pictures, Videos, Music, wherever they are redirected, OneDrive included) where they are, whether moved from the shelf, by dragging or by cut and paste. They can still be copied.
- Layout editor (Settings > Appearance > Layout): reorder and hide the toolbar's buttons and the sidebar's sections.
- Each folder remembers its own view and sort.
- Folder sizes in the list, from the index.
- Extract 7z and tar archives as well as ZIP.
- Keep running in the background: closing hides the window, so Seek reopens in about 70 ms; Quit Seek from the command palette.
- Glass controls: subtle glass on the toolbar, tabs and selection.
- Right-click menus laid out like Windows 11's: icons, shortcuts on the right, the less-used actions under More, and View, Sort by and New submenus on empty space. Properties opens with Alt+Enter.
- Show more options: the full Windows context menu, in the app's theme, and an option for right-click to open it directly.
- Seek as other apps' Open and Save dialogs, part of Default file manager: the dialog opens in a Seek tab with an Open or Save bar, with the file types, name and overwrite question the app asked for. Apps that add their own controls, apps running as administrator and 32-bit apps keep Windows' dialog, as does the button beside Cancel. The dialog's DLL travels inside seek.exe and is written to the data folder per version, so updates never have to replace a DLL an app has loaded. Adapted from rustyfiles (MIT).
- Swipe with two fingers on a touchpad to go back (fingers to the right) or forward (to the left). As in browsers, an arrow slides in from the edge, follows the fingers either way, and lifting decides.
- Tabs: the highlight slides to the tab you switch to, a dragged tab is lifted and carried with a gap where it will land, and vertical tabs open and close with the same motion as horizontal ones.
- Photos: filter by year or month from the date chip beside the month heading. A timeline beside the grid has a tick per month and the years beside them; point at it for the month and its counts, click or drag to go there. Each month starts its own row, so a jump lands on that month, and the oldest month can scroll to the top. Videos carry a small play mark.
- Open and Save dialogs in other apps: press Ctrl+G to jump the dialog to the folder open in Seek. Windows draws those dialogs inside each app, so no file manager can replace them; Seek holds Ctrl+G only while one is in front.
- Tab layout (Settings > Appearance): Horizontal, a row above the files, or Vertical, listed in the sidebar.
- Settings groups Files and search (Browsing, Seek and Windows, Search) and Previews (Information panel, Pictures and video) under subheadings.
- Glass and background settings: Hue, Saturation, Darkness and both opacities are single label, slider and value rows; the glass reach is one choice (Sidebar and toolbar, Also controls, Everything), and Grain has its own row.

#### Faster

- A 100,000-file folder opens in about 0.28 s (release build, launch to list on screen; 0.52 s in 1.2.2). It is read once at start-up instead of two or three times, and re-checking unchanged rows no longer holds up the window.
- Start-up no longer waits about 0.5 s on a font lookup: every folder opens in 0.2 to 0.3 s.
- A large folder is held in memory once instead of three times: with 100,000 files open Seek uses about 82 MB (private working set, settled; 181 MB before), with 10,000 files about 39 MB. Numbers: `docs/benchmarks/release-1.3.0-open-folder.json`.
- DirectX starts on a background thread during start-up.
- Opening files no longer waits on the search thread; Quick Look scrolls long Markdown as a virtual list.

#### Removed

- Fewer switches in Files and search: folder sizes, remembering each folder's view and reopening panes and tabs are always on; hidden files are toggled from the toolbar; the drag-open delay is fixed at 650 ms.

#### Fixed

- Palette Intensity now visibly colours the frame in the dark theme too: grey at 0, the palette's colour at 100.
- With "Windows menu on right-click" on, Seek's own menu no longer flashes up before the Windows one.
- Windows' menu is built ahead for the selection and the open folder, so right-click (with Windows menu on right-click) and Show more options open without the shell extensions' 0.2-0.7 s wait.
- Settings: Grain has its own row; buttons are smaller with their text centred; "Choose..." on Glass and background no longer shows garbled characters.
- The open place in the sidebar is set in medium weight instead of a dot beside it.
- Photos: the month highlight slides between months; picking one of the last months keeps it marked.
- Show more options opens at once and where Seek's menu was, not off to the side; Windows' menu is built while Seek's is open.
- The view switcher's highlight stays centred on its button; it drifted on Columns and Photos.
- Columns: hover and selection span the column with the chevron at its edge, instead of a box around the name.
- The information panel shows a folder's size, measured from the index, instead of "See selection totals".
- Photos with nothing to show explains why and offers Show all files (or Show all dates).
- Settings: a compact, centred Done; the Agents folder row no longer leaves empty space below it.
- With vertical tabs, hiding the sidebar puts the tabs back above the files instead of hiding them.
- The path bar folds middle folders into one ellipsis instead of cutting every name; long file names end in an ellipsis.
- Light themes: secondary text now meets 4.5:1 contrast on every palette.
- Details and program previews no longer hang on a fresh download.
- The file list is guarded against stale or misplaced rows after a restore; folder icons stay cached when their size fills in.
- Storage cleanup never offers tool installs, never breaks npx tools, deletes a folder all or nothing and finishes interrupted cleanups.

## 1.2.2 - 2026-12-06

Seek 1.2.2 makes deleting reliable and immediate everywhere, including thousands of files at once, fixes multi-word searches that behaved as if only the last word counted, keeps the best name matches from being cut from results, restores Enter in the search box, and stops Seek from using CPU while it is minimized. Saved data from earlier versions is kept.

#### Deleting files

- Deleted items now leave All locations straight away, including the remembered first page shown when you return to it, instead of lingering until the index caught up.
- Fixed deletes that silently did nothing after a large delete: once the operation history filled up, every later delete was refused. The history now rolls over to a fresh file and keeps working.
- Deleting thousands of files, such as a full `%temp%` folder, is much faster. A permanent delete records only the items you selected rather than every file inside them, and every removed item is still reported back so the views update.
- A delete no longer stops when one of the selected items has already disappeared (common in Temp folders); the vanished item is skipped and the rest are deleted.
- Large deletes no longer freeze the file list or panes: removed items are matched against a set instead of being compared one by one, and each affected folder refreshes once.
- Recycling, moving and copying many files no longer slow down as the selection grows: each item is looked up by index instead of being compared with every selected path.
- File operations that fail now show a short message explaining why, instead of failing silently.

#### Search

- Fixed multi-word searches that seemed to use only the last word. A word could be matched by letters scattered across a long file or folder name (`quarterly` inside `SquareTile44x44.targetsize-48…`), so the first word was satisfied by noise. Each word now has to appear as real runs of letters: anywhere in a name, or at the start of words in it. Abbreviations (`relnotes` for `release-notes`, `fb` for `FooBar`), words inside names (`port` in `report`) and one-letter typos still match, and excluded words (`!word`) follow the same rule.
- Names holding every search word now always reach the results. Seek kept the best 200 matches by score before putting the cleanest name matches first, so a file such as `seek-icon.png` for "seek icon", or `Setup-2.4.exe` for "setup 2", could be cut behind looser matches. When the page fills, the best names holding every word now join in before ordering.
- Pressing Enter in the search box chooses the highlighted suggestion ("Name contains" or "Content contains") again, instead of opening the first result.
- Highlighting in results marks exactly what the search matched, including typo matches.

#### Performance

- Seek no longer works in the background while its window is minimized or hidden. The start view (All locations, newest first) re-ran a whole-drive search and redrew every few seconds whenever any file on the disk changed; it now waits until the window is shown again and refreshes once. On a busy machine this cut idle CPU use from about 7 seconds per minute to under half a second.

## 1.2.1 - 2026-12-02

Seek 1.2.1 adds synchronized audio to inline video playback, makes Quick Look video filmstrips load instantaneously and reliably across short clips and long movies, fixes Glass Soft Blur, Grain, and backdrop transitions, tightens search ranking and edge cases, reduces startup latency and background CPU/disk activity, and refines top toolbar button spacing. Saved data from earlier versions is kept.

#### Video playback and Quick Look

- Added synchronized audio playback for videos in Quick Look and Video Document panes using native Win32 audio output (`waveOut`, 48 kHz stereo PCM via `ffmpeg`) locked to the hardware audio clock for drift-free A/V synchronization during playback, pause, seek, trim, and mute toggling.
- Added a Quick Look mute toggle button and `M` keyboard shortcut with a 2 ms PCM fade ramp that mutes playback cleanly without modifying Windows Volume Mixer settings, synced with the video editor's mute toggle.
- Eliminated UI-thread stalls when opening MP4 previews by replacing synchronous header probing during render with a streaming, seek-based ISO BMFF atom walker that parses even multi-megabyte `moov` boxes on long movies in under a millisecond with minimal memory use.
- Sped up Quick Look filmstrip generation across short clips and high-bitrate/4K/HEVC videos using parallel batched extraction with resilient keyframe fallbacks, zero-poll async channel wakeups, and larger in-memory video caching (up to 24 videos) without dropping cached GPU textures.
- Fixed race conditions and duplicate worker contention between background video pre-warming and active Quick Look loading, added strict single-neighbor pre-warming at below-normal thread priority, monotonic load-generation tracking, and a bounded failed-path guard.

#### Appearance, glass and toolbar polish

- Decoupled Grain from Glass style presets so changing styles (`Clear`, `Frost`, `Tinted`, `Solid`) no longer clears Grain or hides style controls, rendered the grain overlay consistently across Glass, Solid, and Light themes (automatically disabled only in Windows High Contrast), and fixed preview tiling across wide settings sheets.
- Fixed Glass Soft Blur to use standard Windows 11 Mica (`DWMSBT_MAINWINDOW`) with lighter surface overlays so the soft blur is clearly visible instead of looking nearly solid, while leaving Strong Blur (Acrylic) unchanged.
- Eliminated the screen flash when switching between Strong Blur and Soft Blur by skipping unnecessary legacy accent teardown and redundant DWM frame extensions when transitioning directly between Windows 11 DWM backdrops, and synchronizing surface repaint with the backdrop swap.
- Increased spacing and inner padding between buttons in the top toolbar's View switcher (`List`, `Icons`, `Gallery`, `Columns`) and Options group (`Show hidden`, `Sort`, `Info`, `Settings`, `More`), aligning hover highlights and the sliding view indicator cleanly on a 28 px button height.

#### Search ranking and query edge cases

- Improved dotted-filename matching (such as `start.bat`) with dedicated dotted-segment matching, prevented single-edit prefix matching from confusing `.` with `-`, split plain queries on path separators, and strengthened whole-name and stem match bonuses across exact, prefix, fuzzy, and ranked search paths.
- Switched active searches automatically to Best Match sorting while preserving and restoring the user's browsing sort order when the search box is cleared.
- Fixed an 8-token panic and Unicode NFC normalization edge case in `name:` queries, made `scope` matching case-insensitive, ignored empty entries from trailing commas in `ext:` filters, and sorted filter-only live searches newest-first.

#### Startup and background performance

- Removed artificial startup polling delays so the UI receives index readiness immediately, parallelized index structure validation and bounded top-k All Locations queries, moved index memory prefaulting to a cancellable background thread, and restored the initial folder asynchronously without blocking the first frame.
- Deferred Worktrees pre-warming until the main index is ready, added one-shot 30-second idle search-cache trimming with zero periodic idle wakeups, and coalesced rapid filesystem change bursts over a 3-second settle window to skip redundant folder and Largest rescans.

## 1.2.0 - 2026-11-27

Seek 1.2.0 brings GPU-accelerated inline picture and video editing, syntax-highlighted and selectable code previews with `.env` secret masking, instant previews and 60-120 FPS video playback, improved multi-word search ranking, smoother sidebar and navigation transitions, dynamic Storage Cleanup and Recycle Bin tracking, and a more reliable in-app updater. Saved data from earlier versions is kept.

#### Previews and inline editing

- Added palette-matched syntax highlighting for 25 languages (Rust, TypeScript/JavaScript, Python, JSON, TOML, YAML, Markdown, C/C++, C#, Java, HTML, XML, CSS/SCSS, SQL, Go, Kotlin, Swift, Ruby, PHP, Lua, PowerShell, Shell, Dockerfile, ini/conf, diff/patch, `.env`), rendered for the visible range only across the info panel, Quick Look, Document panes and Markdown code blocks.
- Added instant, zero-flicker text, code, `.env`, JSON and XML previews with a slim centered line-number gutter, a smooth sliding `Formatted` / `Raw` segmented control (up to 5 MiB), and an explicit undoable `Format document` action in the editor.
- Added `.env` secret masking in previews, content search snippets and MCP `read_text` (deterministic masks that never leak real value length, per-value click-to-reveal, Reveal/Hide all, automatic re-hide, pre-edit notice, and controls in Settings > Previews and Settings > Agents).
- Added selectable read-only text, code and Markdown previews with immediate first-click drag selection, double/triple-click selection, palette-matched selection tint, `Ctrl+A`, `Ctrl+C` and right-click `Copy`.
- Added a single global `Wrap long lines` setting in Settings > Previews (off by default) to keep preview headers clean.
- Added 60 FPS GPU-accelerated inline picture editing in Quick Look and picture Document panes: 8-handle crop (4 corners, 4 edge handles, rule-of-thirds guides, and `Free`, `1:1`, `4:3`, `16:9` presets), 90-degree rotate, flip, pen, highlighter, arrow, rectangle, ellipse, text, and permanent pixel-level redaction (with EXIF stripping), 7 curated ink colours, `S`/`M`/`L` stroke widths, editable marks until save, `Ctrl+Z` undo and `Ctrl+Shift+Z` / `Ctrl+Y` redo, cancellable full-resolution export, and `Save a Copy` (default) or atomic `Replace Original` with confirmation.
- Added inline video playback and editing in Quick Look and Video Document panes (powered by `ffmpeg`/`ffprobe` with no console window): real-time playback (`Space`), scrubbing filmstrip, draggable trim handles, 8-handle crop, 90-degree rotate, mute audio, `Save frame` PNG export, cancellable export with progress, and `Save a Copy` or atomic `Replace Original`.
- Upgraded video playback to locked 60-120 FPS pacing using a high-resolution Windows timer, pure-Rust ISO BMFF MP4 header probing, raw-BGRA frame extraction, parallel keyframe filmstrips for longer clips, cached shell thumbnails, and background pre-warming so videos open and play back smoothly without stalling or showing stale thumbnails.
- Made PNG/JPEG previews and Quick Look feel immediate via adjacent-row preview prefetching and instant cached-thumbnail fallback, and fixed `Space` / `Esc` shortcuts so Quick Look can always be dismissed cleanly even when a video is playing or paused.
- Fixed executable (`.exe`) icons that Windows returned inside an oversized framed tile by trimming the outer frame cleanly.
- Added instant multi-select summary counts and combined sizes in the information panel.

#### Search, browsing and navigation

- Improved multi-word filename search ranking so items whose filename contains every search word together rank ahead of items matching only one word in the filename and another in a parent path.
- Upgraded `Ctrl+L` to pre-fill and select the current folder path, support `Tab` live disk path completion, and reveal a file inside its parent folder when pressing Enter on a file path.
- Made `Show in folder` (`Ctrl+Shift+O`) work consistently across the file list, search results, Jump palette and Recent files, opening the parent folder, selecting the item and scrolling it into view.
- Added brief centered confirmation toasts (2.5 s, toggleable in Settings > Files and search > `Show confirmations`) for Copy path, Copy name, Copy, Cut, Paste, Undo, Redo, Save frame, and pinning folders.
- Added inline `Edit` / `Done` reordering and visibility controls to sidebar `Locations`, full-width cards in Settings > Locations, and persisted independent folding for `Favorites` and `Locations`.
- Added smooth sliding active pill indicators across sidebar Favorites, Tools (`Storage` / `Worktrees`) and Settings navigation with exact 4 px grid heights and 4 px row gaps for zero DPI drift at 125%, 150% and 175% Windows scaling.
- Added a subtle spring-in content transition when switching sidebar views/folders or toggling hidden files, plus compact back-navigation controls (`<`, `Alt+Left`, `Esc`, or clicking the active tool row) to return seamlessly from Storage and Worktrees to the previous folder.
- Fixed the toolbar Sort button dropdown so it opens reliably on the first click.

#### Storage, Cleanup, Duplicates and Worktrees

- Aligned Storage byte display with Windows File Explorer binary (1024-based) sizes and cached drive lists and pre-warmed measurements so opening Storage shows "By kind" and largest folders immediately.
- Deepened safe Storage Cleanup discovery (more developer, AI/editor, browser, shader, log and installer caches, deeper Chromium/Electron profile discovery, and build folders in projects untouched for 7+ days) while keeping sign-in tokens, packages and tracked source folders untouched.
- Fixed Recycle Bin size updates after moving files from Cleanup, Duplicates or Similar Images: reads both per-drive shell queries and `$I*` Recycle Bin metadata headers, clears stale finished Recycle Bin notices, and updates drive capacity promptly.
- Made Cleanup suggestions update dynamically when returning to Storage: clears finished banners from earlier visits, shows day-aware timestamps (`Checked today at HH:MM`, `yesterday at HH:MM`, or date), automatically re-checks stale or post-cleanup reports, and syncs Recycle Bin size immediately.
- Widened Find Duplicates `Search everywhere` coverage down to 64 KB with higher file/folder limits and guaranteed home-folder coverage.
- Added Worktrees background pre-warming, replaced text row buttons with clean folder-open and red destructive trash icon buttons, and changed worktree removal to permanently delete the linked worktree and prune Git's admin record behind an explicit confirmation dialog.

#### Performance, visual polish and auto-updater

- Eliminated Storage and Worktrees trackpad scroll lag by skipping hidden file-list, breadcrumb, DataTable and info-panel layout work while a tool page fills the window, caching drive enumeration, and adding a persistent scroll handle to Worktrees.
- Bounded the Storage folder cache and ensured replaced or evicted video cache frames drop GPU textures cleanly.
- Unified primary action button styling across Settings, Storage, Worktrees, Cleanup and editors, with quiet borderless rest states for toolbar and media controls.
- Replaced the sidebar and Settings update icon with a distinct circle-with-upward-arrow icon (no longer sharing the cloud icon used by OneDrive placeholders).
- Hardened the in-app auto-updater with longer WinHTTP timeouts and automatic proxy fallback (`AUTOMATIC_PROXY` -> `NO_PROXY` -> `DEFAULT_PROXY`), moved update launcher startup off the UI thread so Restart never freezes the window, added retry handling for transient post-exit file locks in `Update.ps1`, stopped lingering local `seek-helper.exe` instances before replacing binaries, and normalized 4-part `FileVersion` validation.

## 1.1.1 - 2026-11-25

Seek 1.1.1 makes Cleanup much faster and gives you control over what it removes, lets Storage measure any drive, speeds up All locations, and fixes several window and startup glitches. Saved data from earlier versions is kept.

#### Cleanup

- Each cleanup group has its own checkbox. Clean up selected removes only the groups you ticked, and each group can still be cleaned on its own.
- Caches, temporary files and build folders are now deleted in place instead of being sent to the Recycle Bin. Gigabytes of cache that used to stall in the Recycle Bin dialog now clear in seconds. Downloaded AI models, unfinished downloads and old installers still go to the Recycle Bin.
- Cleaning shows live progress (files and space removed) and a Stop button that takes effect at once. Seek stays responsive while it works.
- Read-only files and links inside caches are handled safely: links are removed themselves, never followed.

#### Storage

- The drive picker lists every drive on the PC and always opens.
- Storage can measure a whole drive, not only indexed folders.
- While the index is still loading, Storage waits and fills in by itself instead of showing an empty page. A drive that is not indexed says so and points to Settings > Locations.

#### Search and browsing

- All locations opens instantly, showing the last results at once while the index answers.
- Jump (Ctrl+K) and the other shortcuts work while the Storage and Worktrees pages are open.

#### Windows and appearance

- Seek's first window appears with its glass already in place, without a see-through or grey flash.
- Column headers and the Settings panel use the glass appearance like the rest of the window.
- The window border is a single line that follows the rounded corners all the way round, with no translucent rim along the edges.
- Relaunching Seek from the taskbar while it is still closing now opens a new window instead of doing nothing.
- Setting descriptions appear in a compact box instead of a long tooltip.

## 1.1.0 - 2026-11-25

Seek 1.1.0 is a large update that turns Seek from a search window into a full file manager: split panes, new views, renaming and organizing tools, a storage page with cleanup and duplicate finding, an MCP server for coding agents, and live folder updates. Saved data from earlier versions is kept.

#### Browsing and windows

- Split panes: split right (Ctrl+\) or down (Ctrl+Shift+\), up to eight panes, each with its own tabs, view, history, selection and scroll. Drag dividers, zoom one pane (Ctrl+Shift+Enter), move focus with F6, and copy or move the selection to the other pane with Alt+F5 and Alt+F6.
- Drag a tab or a sidebar folder onto a pane to split it; clicking a pane focuses it.
- Column view (Ctrl+4) with ancestor and preview columns, alongside List, Icons and Gallery.
- Icon view options (Ctrl+J): icon size, spacing, label position, extra details and thumbnails, remembered per pane.
- Gallery's large preview can be hidden.
- Document panes keep a text, code, Markdown, picture or document file open beside the folder you browse; Ctrl+W closes the focused one.
- Related folders: an optional row of folder chips under the tabs.
- Folders on screen now update the moment they change on disk, including folders outside the indexed locations. A finished download appears at the top of the list at once, and deleted items disappear at once.
- Panes, tabs and folders reopen as you left them; this can be turned off in Settings > Files and search.
- Type a path, an environment variable such as %TEMP%, ~ or cd <folder> in the search field to go straight to a folder.
- ZIP files open like folders (read-only), with Extract here and Compress to ZIP.
- Sidebar groups you create, name, reorder and collapse; drag folders in to pin them. Sidebar icons now carry the accent colour.
- Ctrl+B toggles the sidebar from anywhere; Ctrl+, opens and closes Settings.
- Right-clicking empty space offers New folder, New file, Organize, Paste, view and sort options.

#### Search

- Ranking that favours your own folders: results in Downloads, Desktop, Documents, Pictures and your profile come before matches in app data, Windows, Program Files and build folders, which are demoted but never hidden. Folder weights can be edited in Settings > Files and search > Search ranking.
- New filters mod: and -in: (leave out a folder), and a ? button in the search field that lists the whole syntax.
- Searches work while the index is still being built, and in folders it does not cover.
- Saved and recent searches in the sidebar and in Jump.

#### Files and safety

- Undo and redo for renames, moves, copies and recycling, with an operation history that recovers interrupted work and Put Back for recycled items.
- Batch rename with live preview: Replace text, Number names, and an Advanced mode with a stack of steps (replace with optional regular expressions, add text, overwrite, remove, change case), variables, conflict handling and saved presets. One Undo reverts the whole rename.
- Suggest Names reads a name from each file: a document's title or first heading, a slide deck's first title, an invoice's kind, number and date, music tags, or a photo's date taken. The rules are fixed, so the same file always gets the same suggestion. Names that say nothing (scan0001, untitled, IMG_1234, random IDs) are filled in; a name you chose is only ever offered an alternative. Titles stored in PDF and Office files are used only when the text bears them out, and codes, keys and cover-page headers are never offered as names.
- Organize a folder by type, by date taken (Year and Month folders) or by name (camera sequences and versions of one document), with a review of each group first and one Undo for everything.
- Image tools: convert, resize, rotate and flip copies of pictures, never overwriting the original.
- Consecutive selected rows show as one highlighted block.

#### Storage

- A Storage page with free space, a breakdown by kind and the largest folders with drill-down. Every kind in the key is visible in the bar.
- Cleanup suggestions for caches apps rebuild on their own (developer tools, browsers, editors, chat apps, graphics drivers), old temporary files, crash dumps, app logs, unfinished downloads, old installers and build folders in projects untouched for 90 days. Sign-in tokens, locally installed packages and tracked source folders are never offered, and even small amounts of space are listed. Everything goes to the Recycle Bin and can be undone; emptying the Recycle Bin asks first.
- Find duplicates, in a folder or everywhere: files are confirmed identical by their full contents and checked again just before moving. Hard links, cloud placeholders and system files are left out, and identical folders are found too.
- Similar images, in a folder or everywhere: resized, recompressed and lightly edited copies at three levels, compared upright and by colour and checked at a finer resolution, so different screenshots of one app or unrelated blank pictures are not grouped. Pictures are shown side by side and nothing is selected for you.
- Jump (Ctrl+K) now opens Storage, Find duplicates and Find similar images directly, and starts the search in the folder you are in.

#### Worktrees

- A Worktrees page lists Git repositories and their worktrees with branch, status and rebuildable size. Removing a worktree shows what would be lost and can be undone.

#### Coding agents (MCP)

- seek.exe --mcp makes Seek an MCP server, so agents such as Claude Code, Codex and others can search, read and tidy files through it.
- Settings > Agents: allow agents to change files (off by default), choose the folders they may change, offer every tool, see which agents are connected, connect supported agents, and read an activity log.
- Every agent change stays inside the allowed folders, goes through the same undo history, uses the Recycle Bin and never overwrites; organizing needs a reviewed plan.
- With Seek closed, read-only tools answer from the saved index, which is now saved whenever Seek closes so it includes the latest files.

#### Windows integration

- Seek as the default file manager (optional): folders and drives you open from anywhere, and Win+E, open in Seek. Turning it off restores File Explorer.
- Open in Seek on folders and drives and Show in Seek on files in Explorer's right-click menu.
- Seek is listed when Windows asks which app to open a file with.
- Uninstalling now really restores File Explorer as the folder handler (earlier uninstallers could leave it unset).
- A test or portable copy run with its own data folder never changes Explorer's entries.

#### Appearance

- Glass that reads as glass: one palette-coloured tint, a clear file list and a soft edge. Glass and background settings for tint, blur and a background picture with effects.
- Palettes (Graphite, Harbor, Moss, Ember, Orchid, Tidepool, Dune, Rosewood) set the glass colour, text and accent; Intensity sets how strongly they colour the window, including panes and dialogs.
- One motion system for all animations, which follows the Windows animation setting.
- Checkboxes replace toggles where you choose items; segmented controls show the current mode; the faint duplicate window buttons behind the toolbar are gone.

#### Quick Look and editing

- Quick Look for pictures (zoom, pan, actual size), PDFs, Word and Excel, with keyboard navigation.
- Text, code and Markdown editing with find, rendered Markdown, optional auto-save and backups, and safe saves that keep the file's encoding.

#### Fixes

- The Storage kind bar draws each kind to scale and the key never reads 0% for something that is there.
- Search ranking's Edit opens one Notepad window; its status shows when a restart is needed.
- Documents open beside a wide pane instead of as a narrow column; the status bar path ends in an ellipsis instead of being cut off.
- Many smaller layout, wording and alignment fixes.

#### Performance

- The window no longer redraws continuously while the index catches up.
- Similar images decodes a bounded number of pictures at once, keeping memory to a few hundred MB at most on large folders.

## 1.0.2 - 2026-10-28

- Fixed PDF preview stalls with bounded renderer output collection, cancellation, timeout and Retry.
- Added an enlarged reader with a dedicated toolbar, fixed page controls, Up/Down file navigation, Left/Right page navigation and Escape to close.
- Reduced PDF page-turn overhead with native image decoding, a short-lived selected-PDF renderer and a bounded memory-only cache with adjacent-page prefetch. Cached Word previews are reused too.
- Added modern PowerPoint saved-first-slide artwork and ordered slide-text previews. Full graphical rendering of every slide is not supported.
- All locations now includes files and folders across 500-item pages, with the complete count and pagination controls at the bottom.
- Added Explorer-style folder addresses such as `%TEMP%`, `%USERPROFILE%`, `%APPDATA%`, drive/UNC paths and `~`. Press Enter or choose Open folder; addresses bypass Name and Content scans.
- Centered Enlarge preview and reused the Settings glass-button style in both themes. Kept presentation controls in a fixed position and removed underlying app controls from the enlarged reader.
- Preserved the 1.0.1 installer hotfix, per-user installation, optional desktop shortcut and saved-data retention on uninstall. The recommended download is the Setup EXE; a separate ZIP supports existing in-app updates.

Preview limits remain 32 MiB per document and four seconds per request. Performance depends on the document and system; these changes do not establish a cold-cache startup or 16 ms input-to-present guarantee. No framework version updates.

## 1.0.1 - 2026-10-20

- Added a per-user Setup EXE and native uninstaller, with an optional desktop shortcut and saved-data retention by default. The helper is never installed automatically.
- Corrected the Setup EXE's optional test-argument error handling; the published installer now writes and registers its native uninstaller instead of falsely reporting an installation failure.
- Enlarged the content-search location field.
- All locations now shows labelled recent files during a first index instead of waiting for the full drive index. Early results remain provisional while the complete scan continues.
- Fixed search-suggestion placement relative to the actual search field on resize.
- Tabs retain bounded shared row snapshots while refreshing; list icons no longer wait behind large previews. Added brief tab transitions respecting Windows animation preferences.
- Improved Unicode and legacy Windows text decoding; binary/mixed logs show an explicit unavailable state instead of lossy gibberish.
- Confirmed deletions immediately update active/saved views and cannot return from stale index/cache replies. Enabled Windows operation progress/error dialogs.
- Improved Ctrl/Shift selection, keyboard focus and wheel routing. Permanent deletion defaults to Delete permanently, with arrow/Tab navigation and Escape cancellation, as requested.
- Added supported-Windows system acrylic handling for glass transitions; older systems retain the fallback.
- Existing in-app updates continue through a separate checksummed ZIP asset. No framework upgrade.

Coverage limits include the original mixed-format driver log, HDR/mixed DPI, Windows 10, a second Windows account and visual proof of every transition. Test-profile timings are not release input-to-paint guarantees.

## 1.0.0 - 2026-10-20

Initial public release: filename indexing, tabs, GPUI menus, file operations, scoped content search with saved document text, previews, optional NTFS helper and explicit GitHub updates.
