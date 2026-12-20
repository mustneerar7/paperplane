"""Writes the .DS_Store of a mounted DMG volume: window size, icon positions and background.

Finder shows the background only when the bookmark was made on the volume that ships, so
build-dmg.sh runs this on the image itself. Each box in packaging/macos/dmg-background.svg
goes around the icon placed below and its name.
"""

import sys

from ds_store import DSStore
from mac_alias import Alias, Bookmark

volume = sys.argv[1]
background = f"{volume}/.background.tiff"
TITLE_BAR = 28

with DSStore.open(f"{volume}/.DS_Store", "w+") as store:
    store["."]["vSrn"] = ("long", 1)
    store["."]["bwsp"] = {
        "WindowBounds": "{{240, 240}, {660, %d}}" % (360 + TITLE_BAR),
        "ContainerShowSidebar": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ShowToolbar": False,
    }
    store["."]["icvl"] = ("type", b"icnv")
    store["."]["icvp"] = {
        "viewOptionsVersion": 1,
        "arrangeBy": "none",
        "iconSize": 104.0,
        "textSize": 13.0,
        "labelOnBottom": True,
        "showIconPreview": True,
        "showItemInfo": False,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
        "backgroundType": 2,
        "backgroundColorRed": 1.0,
        "backgroundColorGreen": 1.0,
        "backgroundColorBlue": 1.0,
        "backgroundImageAlias": Alias.for_file(background).to_bytes(),
    }
    store["."]["pBBk"] = Bookmark.for_file(background)
    store["Paperplane.app"]["Iloc"] = (124, 160)
    store["Applications"]["Iloc"] = (536, 160)
