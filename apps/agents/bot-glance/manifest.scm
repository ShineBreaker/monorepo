(use-modules (guix profiles))

(specifications->manifest
 '("rust"
   "rust:cargo"
   "rust:tools"
   "just"
   "git"
   "pkg-config"
   "gcc-toolchain"
   "gtk"
   "webkitgtk"
   "gtk4-layer-shell"
   "wayland"
   "wayland-protocols"
   "xz"
   "libtiff"
   "gstreamer"
   "gst-plugins-base"
   "gst-plugins-good"
   "gst-plugins-bad"))
