(define steam-fixed
  (package
   (name "steam")
   (version "1")
   (source #f)
   (build-system gnu-build-system)))

(define %system-firmware
  (list bluez-firmware steam-fixed))
