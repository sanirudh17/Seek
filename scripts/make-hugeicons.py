#!/usr/bin/env python3
"""Write Seek's icons from the Hugeicons free set (MIT).

    npm pack @hugeicons/core-free-icons@4.5.2 --ignore-scripts
    tar xzf hugeicons-core-free-icons-4.5.2.tgz
    python -I scripts/make-hugeicons.py package/dist/esm

The package's files are read as text, never run. Every line below names the
Hugeicons glyph behind one of Seek's files, so no icon is drawn by hand.
"""
import pathlib
import re
import sys

STROKE = "1.75"
ICONS = {
    # Drawn by hand until 1.4; now the real glyphs.
    "clock": "Clock01",
    "copy": "Copy01",
    "external-link": "LinkSquare02",
    "eye": "View",
    "eye-off": "ViewOffSlash",
    "git-branch": "GitBranch",
    "hard-drive": "HardDrive",
    "pause": "Pause",
    "pencil": "PencilEdit02",
    "settings": "Settings01",
    "trash": "Delete02",
    "update-circle": "CircleArrowUp02",
    "volume": "VolumeHigh",
    "tool-arrow": "ArrowUpRight01",
    "tool-box": "Square",
    "tool-circle": "Circle",
    "tool-crop": "Crop",
    "tool-eraser": "Eraser01",
    "tool-flip": "FlipHorizontal",
    "tool-frame": "Camera01",
    "tool-highlight": "Highlighter",
    "tool-mute": "VolumeOff",
    "tool-pen": "Pen01",
    "tool-redact": "Blur",
    "tool-redo": "Redo02",
    "tool-rotate": "RotateClockwise",
    "tool-select": "Cursor01",
    "tool-text": "TextFont",
    "tool-trim": "Scissor01",
    "tool-trim-in": "ArrowRightDouble",
    "tool-trim-out": "ArrowLeftDouble",
    "tool-undo": "Undo02",
    "saved-commands": "CommandLine",
    # Redrawn from the current release, so the whole set matches.
    "add-01": "PlusSign",
    "cancel-01": "Cancel01",
    "cloud-download": "CloudDownload",
    "download": "Download01",
    "folder-open": "FolderOpen",
    "grid-view": "GridView",
    "help-circle": "HelpCircle",
    "information": "InformationCircle",
    "music": "MusicNote01",
    "pane-zoom-in": "ArrowExpand01",
    "pane-zoom-out": "ArrowShrink01",
    "pie-chart": "PieChart",
    "share": "Share01",
    "sort-arrows": "ArrowUpDown",
    "source-code": "SourceCode",
    "menu/delete": "Delete02",
    "menu/extract": "FolderExport",
    "menu/new": "PlusSign",
    "menu/new-folder": "FolderAdd",
    "menu/new-tab": "AddSquare",
    "menu/organize": "FolderTree",
    # Glyphs that fell back to the component library's Lucide set.
    "arrow-left": "ArrowLeft02",
    "arrow-right": "ArrowRight02",
    "asterisk": "Asterisk",
    "ban": "Unavailable",
    "book-open": "BookOpen01",
    "calendar": "Calendar03",
    "cloud": "Cloud",
    "command": "Command",
    "folder-input": "FolderImport",
    "home": "Home03",
    "mic": "Mic01",
    "star": "Star",
    "user": "User",
    "wrench": "Wrench01",
    "delete-back": "DeletePutBack",
    "github": "Github01",
    "inspector": "CursorInWindow",
    "maximize": "ArrowExpand01",
    "minimize": "ArrowShrink01",
    "panel-bottom": "PanelBottom",
    "panel-bottom-open": "PanelBottomOpen",
    "panel-left-close": "PanelLeftClose",
    "panel-left-open": "PanelLeftOpen",
    "panel-right-close": "PanelRightClose",
    "panel-right-open": "PanelRightOpen",
    # The selection bar, the shelf and Storage.
    "archive": "Archive02",
    "clean": "Clean",
    "download-again": "InstallingUpdates01",
    "image-tools": "Image02",
    "pdf": "Pdf01",
    "recycle": "Recycle03",
    "rotate-left": "RotateCcw",
    "rotate-right": "RotateCw",
    "flip-vertical": "FlipVertical",
    "resize": "SquareArrowExpand01",
    "convert": "SquareArrowDataTransferHorizontal",
    "files": "Files01",
    # PDF tools, pinned and grouped tabs, requests to an agent.
    "merge": "Merge",
    "split": "Split",
    "pin": "Pin",
    "pin-off": "PinOff",
    "tab-group": "FolderLibrary",
    "tab-ungroup": "FolderRemove",
    "ask": "BubbleChatQuestion",
    "magic": "MagicWand01",
    "text-scan": "TextSearch",
}

node = re.compile(r'\["(\w+)",\s*\{(.*?)\}\]', re.S)
attr = re.compile(r'(\w+):\s*"([^"]*)"')


def kebab(name):
    return re.sub(r"[A-Z]", lambda m: "-" + m.group().lower(), name)


def svg(source):
    out = []
    for tag, body in node.findall(source):
        attrs = []
        for key, value in attr.findall(body):
            if key == "key":
                continue
            if key == "strokeWidth":
                value = STROKE
            attrs.append(f'{kebab(key)}="{value.replace("currentColor", "white")}"')
        out.append(f"<{tag} {' '.join(attrs)}/>")
    assert out, "no shapes found"
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">'
        + "".join(out)
        + "</svg>\n"
    )


def main():
    package = pathlib.Path(sys.argv[1])
    target = pathlib.Path(__file__).resolve().parent.parent / "app/assets/hugeicons"
    missing = [f"{n} ({g})" for n, g in ICONS.items() if not (package / f"{g}Icon.js").is_file()]
    if missing:
        sys.exit("Not in this package: " + ", ".join(missing))
    for name, glyph in ICONS.items():
        text = (package / f"{glyph}Icon.js").read_text(encoding="utf-8")
        (target / f"{name}.svg").write_text(svg(text), encoding="utf-8", newline="\n")
    print(f"{len(ICONS)} icons written")


main()
