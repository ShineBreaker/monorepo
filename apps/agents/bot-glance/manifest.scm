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
   "gtk4-layer-shell"
   "cairo"
   "pango"
   "glib"
   "wayland"
   "wayland-protocols"
   "libvpx"
   "libtiff"
   "xz"))
