# dmgbuild settings: the window that opens when the .dmg is mounted.
# The app sits on the left, an Applications shortcut on the right, and the
# background (tools/make_art.py) draws the arrow between them.
# Positions are icon centers in points and must match tools/make_art.py.
import os.path

application = defines.get("app", "dist/AI to CDR.app")  # noqa: F821 (dmgbuild provides defines)
appname = os.path.basename(application)
here = os.path.dirname(os.path.abspath(globals().get("__file__", "packaging/dmg_settings.py")))

format = "UDZO"
filesystem = "HFS+"
files = [application]
symlinks = {"Applications": "/Applications"}
icon_locations = {
    appname: (150, 190),
    "Applications": (450, 190),
}
# dmgbuild also picks up dmg-background@2x.png for Retina screens
background = defines.get("background", "packaging/dmg-background.png")  # noqa: F821
window_rect = ((200, 120), (600, 400))
default_view = "icon-view"
icon_size = 128
text_size = 13
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
include_icon_view_settings = True
