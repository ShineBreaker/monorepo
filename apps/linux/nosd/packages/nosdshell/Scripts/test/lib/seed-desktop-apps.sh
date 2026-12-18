#!/usr/bin/env bash
# Populate the isolated launcher's benchmark or verification fixture.
set -eu
app_dir=$1
case "$2" in
  bench)  telegram_icon=telegram-desktop; calc_comment="Spreadsheet app" ;;
  verify) telegram_icon=telegram; calc_comment="Spreadsheet" ;;
  *) exit 2 ;;
esac
mkdir -p "$app_dir"

write_app() { # write_app <file> <Name> <Icon> <Exec> <Categories> <Comment>
    printf '%s\n' '[Desktop Entry]' 'Type=Application' "Name=$2" "Exec=$4" "Icon=$3" \
        "Comment=$6" "Categories=$5" 'Terminal=false' > "$app_dir/$1.desktop"
}
write_app nosd-firefox       "Firefox"        "firefox"                 "firefox"                "Network;WebBrowser"     "Browse the web"
write_app nosd-thunderbird   "Thunderbird"    "thunderbird"             "thunderbird"            "Network;Email"          "Email and news client"
write_app nosd-telegram      "Telegram"       "$telegram_icon"          "telegram-desktop"       "Network;InstantMessaging" "Instant messaging"
write_app nosd-vlc           "VLC Media Player" "vlc"                   "vlc"                    "AudioVideo;Video;Player" "Play audio and video"
write_app nosd-rhythmbox     "Rhythmbox"      "rhythmbox"               "rhythmbox"              "AudioVideo;Audio"       "Music player"
write_app nosd-gimp          "GIMP"           "gimp"                    "gimp"                   "Graphics;2DGraphics"    "Image editor"
write_app nosd-inkscape      "Inkscape"       "inkscape"                "inkscape"               "Graphics;VectorGraphics" "Vector graphics editor"
write_app nosd-steam         "Steam"          "steam"                   "steam"                  "Game"                   "Game platform"
write_app nosd-0ad           "0 A.D."         "0ad"                     "0ad"                    "Game;StrategyGame"      "Real-time strategy game"
write_app nosd-writer        "LibreOffice Writer" "libreoffice-writer"  "libreoffice --writer"   "Office;WordProcessor"   "Word processor"
write_app nosd-calc          "LibreOffice Calc"   "libreoffice-calc"    "libreoffice --calc"     "Office;Spreadsheet"     "$calc_comment"
write_app nosd-evince        "Document Viewer"    "evince"              "evince"                 "Office;Viewer"          "View PDF documents"
if [[ $2 == verify ]]; then
  write_app nosd-feedreader    "Feed Reader"    "internet-news-reader"    "feedreader"             "News;"                  "Read RSS feeds"
  write_app nosd-okular        "Okular"         "okular"                  "okular"                 "Office;TextEditor"      "Document viewer"
fi
write_app nosd-vscode        "Visual Studio Code" "code"                "code"                   "Development;IDE"        "Code editor"
write_app nosd-gitg          "gitg"           "git"                     "gitg"                   "Development;RevisionControl" "Git client"
write_app nosd-files         "Files"          "system-file-manager"     "nautilus"               "System;FileManager"     "File manager"
write_app nosd-terminal      "Terminal"       "utilities-terminal"      "alacritty"              "System;TerminalEmulator" "Terminal emulator"
write_app nosd-settings      "Settings"       "preferences-system"      "gnome-control-center"   "System;Settings"        "System settings"
write_app nosd-imageviewer   "Image Viewer"   "eog"                     "eog"                    "Graphics;Viewer"        "View images"
write_app nosd-pluma         "Pluma Text Editor" "accessories-text-editor" "pluma"               "Utility;TextEditor"     "Text editor"
