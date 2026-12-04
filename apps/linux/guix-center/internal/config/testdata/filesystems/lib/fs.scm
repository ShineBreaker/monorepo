;;; 文件系统：字面 tmpfs、subvol 与 bind 的 map，以及带机器键的 EFI 设备。
(define %tmpfs
  (list (file-system
         (mount-point "/")
         (device "tmpfs")
         (type "tmpfs")
         (flags '(no-atime))
         (options "mode=0755"))
        (file-system
         (mount-point "/var/lock")
         (device "tmpfs")
         (type "tmpfs")
         (options "mode=1777"))))

(define %subvols
  (map (match-lambda
         ((subvol mount-point)
          (file-system
           (device (file-system-label (machine-required 'btrfs-label)))
           (mount-point mount-point)
           (type "btrfs")
           (options (string-append "subvol=" subvol ",compress=zstd:3"))
           (create-mount-point? #t))))
       '(("SYSTEM/@boot" "/boot")
         ("SYSTEM/@data" "/var/lib"))))

(define %bind-mounts
  (map (lambda (dir)
         (file-system
          (mount-point (string-append "/home/" username "/" dir))
          (device (string-append (machine-required 'data-root) "/" dir))
          (type "none")
          (flags '(bind-mount))
          (options "x-gvfs-hide")))
       (machine-required 'data-dirs)))

(define %efi
  (file-system
   (device (uuid (machine-required 'esp-uuid) 'fat))
   (mount-point "/efi")
   (type "vfat")))

(define %fs
  (append %bind-mounts %subvols %tmpfs (list %efi)))
