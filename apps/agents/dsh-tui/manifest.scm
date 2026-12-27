(use-modules (guix profiles))

(specifications->manifest
 '("rust"
   "rust:cargo"
   "rust:tools"
   "just"
   "git"
   "gcc-toolchain"))
